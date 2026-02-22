use anyhow::{Context, Result};
use rust_decimal_macros::dec;
use std::sync::Arc;
use tokio::sync::broadcast;
use tokio::time::{Duration, interval};
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};

use trading_bot::config::{AppConfig, TradingMode};
use trading_bot::exchange::binance::rest_client::BinanceRestClient;
use trading_bot::exchange::binance::ws_client::BinanceWsClient;
use trading_bot::exchange::paper::PaperExchange;
use trading_bot::exchange::{ExchangeClient, MarketEvent};
use trading_bot::execution::order_manager::OrderManager;
use trading_bot::execution::position::PositionStore;
use trading_bot::execution::reconciler::Reconciler;
use trading_bot::market_data::basis::BasisTracker;
use trading_bot::market_data::funding::FundingTracker;
use trading_bot::market_data::order_book::OrderBookTracker;
use trading_bot::metrics::pnl::PnlTracker;
use trading_bot::metrics::reporter::MetricsReporter;
use trading_bot::risk::limits::{RiskDecision, RiskManager};
use trading_bot::strategy::basis_arb::BasisArbStrategy;
use trading_bot::strategy::Strategy;

#[tokio::main]
async fn main() -> Result<()> {
    // Initialize tracing
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(true)
        .with_thread_ids(false)
        .init();

    // Load configuration
    let config_path = std::env::args().nth(1);
    let config = AppConfig::load(config_path.as_deref())
        .context("Failed to load configuration")?;

    info!(
        mode = ?config.mode.trading_mode,
        symbols = ?config.strategy.symbols,
        "Starting trading bot"
    );

    // Create exchange client based on mode
    let client: Arc<dyn ExchangeClient> = match config.mode.trading_mode {
        TradingMode::Paper => {
            info!("Running in PAPER trading mode");
            Arc::new(PaperExchange::new(dec!(100000)))
        }
        TradingMode::Live => {
            if config.exchange.api_key.is_empty() || config.exchange.secret_key.is_empty() {
                anyhow::bail!("API key and secret key are required for live trading");
            }
            info!("Running in LIVE trading mode");
            Arc::new(
                BinanceRestClient::new(config.exchange.clone())
                    .context("Failed to create Binance REST client")?,
            )
        }
    };

    info!(paper = client.is_paper(), "Exchange client initialized");

    // Setup broadcast channel for market events
    let (market_tx, _) = broadcast::channel::<MarketEvent>(4096);

    // Setup cancellation token for graceful shutdown
    let cancel = CancellationToken::new();

    // Create components
    let strategy = BasisArbStrategy::new(&config.strategy);
    let risk_manager = RiskManager::new(&config.risk);
    let order_manager = OrderManager::new(Arc::clone(&client), &config.strategy);
    let reconciler = Reconciler::new(Arc::clone(&client));
    let mut position_store = PositionStore::new();
    let mut order_book = OrderBookTracker::new();
    let mut basis_tracker = BasisTracker::new();
    let mut funding_tracker = FundingTracker::new();
    let pnl_tracker = PnlTracker::new();

    // Start WebSocket feeds
    let ws_client = BinanceWsClient::new(
        config.exchange.spot_ws_url.clone(),
        config.exchange.futures_ws_url.clone(),
        config.strategy.symbols.clone(),
        market_tx.clone(),
    );

    let ws_cancel = cancel.clone();
    let ws_handle = tokio::spawn(async move {
        ws_client.run(ws_cancel).await;
    });

    // Subscribe to market events
    let mut market_rx = market_tx.subscribe();

    // Metrics reporting interval
    let mut metrics_interval = interval(Duration::from_secs(config.metrics.report_interval_secs));

    // Reconciliation interval (every 5 minutes)
    let mut reconcile_interval = interval(Duration::from_secs(300));

    // Setup Ctrl+C handler
    let shutdown_cancel = cancel.clone();
    tokio::spawn(async move {
        tokio::signal::ctrl_c()
            .await
            .expect("Failed to install Ctrl+C handler");
        info!("Shutdown signal received, stopping...");
        shutdown_cancel.cancel();
    });

    info!("Event loop starting — waiting for market data...");

    // Main event loop
    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                info!("Shutting down event loop");
                break;
            }

            event = market_rx.recv() => {
                match event {
                    Ok(MarketEvent::SpotTicker(ticker)) => {
                        order_book.update(&ticker);

                        // Update basis for this symbol
                        if let Some(basis) = basis_tracker.update(&ticker.symbol, &order_book) {
                            // Evaluate strategy
                            let has_position = position_store.has_open_position(&ticker.symbol);
                            let funding = funding_tracker.get(&ticker.symbol);

                            if let Some(signal) = strategy.evaluate(&basis, funding, has_position) {
                                // Risk check
                                let decision = risk_manager.check(
                                    &signal,
                                    &position_store,
                                    config.strategy.position_size_usdt,
                                );

                                match decision {
                                    RiskDecision::Allowed => {
                                        info!(signal = %signal, "Executing signal");
                                        if let Err(e) = order_manager
                                            .execute_signal(&signal, &order_book, &mut position_store)
                                            .await
                                        {
                                            error!(error = %e, "Order execution failed");
                                        }
                                    }
                                    RiskDecision::Rejected(reason) => {
                                        warn!(signal = %signal, reason = %reason, "Signal rejected by risk manager");
                                    }
                                }
                            }
                        }
                    }

                    Ok(MarketEvent::FuturesTicker(ticker)) => {
                        order_book.update(&ticker);
                        // Basis is recalculated on spot tick
                    }

                    Ok(MarketEvent::MarkPrice(data)) => {
                        funding_tracker.update(&data);
                    }

                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        warn!(skipped = n, "Market event receiver lagged");
                    }

                    Err(broadcast::error::RecvError::Closed) => {
                        info!("Market event channel closed");
                        break;
                    }
                }
            }

            _ = metrics_interval.tick() => {
                MetricsReporter::report(
                    &pnl_tracker,
                    &position_store,
                    &order_book,
                    &basis_tracker,
                );
            }

            _ = reconcile_interval.tick() => {
                if !client.is_paper() && position_store.active_count() > 0 {
                    match reconciler.reconcile(&position_store).await {
                        Ok(report) => {
                            if report.mismatches > 0 {
                                warn!(mismatches = report.mismatches, "Reconciliation found mismatches");
                            }
                        }
                        Err(e) => error!(error = %e, "Reconciliation failed"),
                    }
                }
            }
        }
    }

    // Graceful shutdown
    info!("Waiting for WebSocket to close...");
    cancel.cancel();
    let _ = tokio::time::timeout(Duration::from_secs(5), ws_handle).await;

    // Final metrics report
    info!("=== FINAL REPORT ===");
    MetricsReporter::report(
        &pnl_tracker,
        &position_store,
        &order_book,
        &basis_tracker,
    );

    info!("Trading bot shut down gracefully");
    Ok(())
}
