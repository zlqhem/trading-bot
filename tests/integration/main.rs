use rust_decimal_macros::dec;

use trading_bot::config::*;
use trading_bot::exchange::paper::PaperExchange;
use trading_bot::exchange::ExchangeClient;
use trading_bot::exchange::{Market, TickerData};
use trading_bot::execution::order_manager::OrderManager;
use trading_bot::execution::position::PositionStore;
use trading_bot::market_data::basis::BasisTracker;
use trading_bot::market_data::order_book::OrderBookTracker;
use trading_bot::risk::limits::{RiskDecision, RiskManager};
use trading_bot::strategy::basis_arb::BasisArbStrategy;
use trading_bot::strategy::signals::SignalAction;
use trading_bot::strategy::Strategy;

use std::sync::Arc;

fn test_strategy_config() -> StrategyConfig {
    StrategyConfig {
        symbols: vec!["BTCUSDT".to_string()],
        entry_basis_threshold_pct: dec!(0.50),
        exit_basis_threshold_pct: dec!(0.05),
        stop_loss_basis_pct: dec!(2.0),
        position_size_usdt: dec!(1000),
    }
}

fn test_risk_config() -> RiskConfig {
    RiskConfig {
        max_total_exposure_usdt: dec!(10000),
        max_drawdown_pct: dec!(5),
        circuit_breaker_loss_usdt: dec!(500),
        max_positions: 5,
    }
}

#[tokio::test]
async fn test_paper_exchange_spot_order() {
    let exchange = PaperExchange::new(dec!(100000));
    let account = exchange.get_spot_account().await.unwrap();

    let usdt_balance = account
        .balances
        .iter()
        .find(|b| b.asset == "USDT")
        .unwrap();
    assert_eq!(usdt_balance.free, dec!(100000));
}

#[tokio::test]
async fn test_paper_exchange_futures_account() {
    let exchange = PaperExchange::new(dec!(50000));
    let account = exchange.get_futures_account().await.unwrap();
    assert_eq!(account.total_wallet_balance, dec!(50000));
}

#[tokio::test]
async fn test_basis_entry_exit_flow() {
    let mut book = OrderBookTracker::new();
    let mut basis_tracker = BasisTracker::new();
    let strategy = BasisArbStrategy::new(&test_strategy_config());

    // Simulate wide basis (futures premium)
    book.update(&TickerData {
        symbol: "BTCUSDT".to_string(),
        market: Market::Spot,
        best_bid: dec!(50000),
        best_ask: dec!(50010),
        timestamp: 1000,
    });
    book.update(&TickerData {
        symbol: "BTCUSDT".to_string(),
        market: Market::Futures,
        best_bid: dec!(50300),
        best_ask: dec!(50310),
        timestamp: 1001,
    });

    let basis = basis_tracker.update("BTCUSDT", &book).unwrap();
    assert!(basis.basis_pct > dec!(0.5)); // Should be ~0.6%

    // Should generate entry signal (no position)
    let signal = strategy.evaluate(&basis, None, false);
    assert!(signal.is_some());
    assert!(matches!(signal.unwrap().action, SignalAction::Enter));

    // Simulate basis convergence
    book.update(&TickerData {
        symbol: "BTCUSDT".to_string(),
        market: Market::Futures,
        best_bid: dec!(50005),
        best_ask: dec!(50015),
        timestamp: 2000,
    });

    let basis = basis_tracker.update("BTCUSDT", &book).unwrap();
    assert!(basis.basis_pct < dec!(0.05));

    // Should generate exit signal (has position)
    let signal = strategy.evaluate(&basis, None, true);
    assert!(signal.is_some());
    assert!(matches!(signal.unwrap().action, SignalAction::Exit));
}

#[tokio::test]
async fn test_risk_manager_position_limits() {
    let risk_config = test_risk_config();
    let risk_manager = RiskManager::new(&risk_config);
    let store = PositionStore::new();

    let signal = trading_bot::strategy::signals::Signal {
        symbol: "BTCUSDT".to_string(),
        action: SignalAction::Enter,
        basis_pct: dec!(0.6),
        reason: "test".to_string(),
    };

    let decision = risk_manager.check(&signal, &store, dec!(1000));
    assert!(matches!(decision, RiskDecision::Allowed));
}

#[tokio::test]
async fn test_paper_full_trade_cycle() {
    let exchange = Arc::new(PaperExchange::new(dec!(100000)));
    let strategy_config = test_strategy_config();
    let order_manager = OrderManager::new(Arc::clone(&exchange) as Arc<dyn ExchangeClient>, &strategy_config);
    let mut position_store = PositionStore::new();

    // Setup order book with data
    let mut book = OrderBookTracker::new();
    book.update(&TickerData {
        symbol: "BTCUSDT".to_string(),
        market: Market::Spot,
        best_bid: dec!(50000),
        best_ask: dec!(50010),
        timestamp: 1000,
    });
    book.update(&TickerData {
        symbol: "BTCUSDT".to_string(),
        market: Market::Futures,
        best_bid: dec!(50300),
        best_ask: dec!(50310),
        timestamp: 1001,
    });

    // Execute entry signal
    let entry_signal = trading_bot::strategy::signals::Signal {
        symbol: "BTCUSDT".to_string(),
        action: SignalAction::Enter,
        basis_pct: dec!(0.6),
        reason: "test entry".to_string(),
    };

    order_manager
        .execute_signal(&entry_signal, &book, &mut position_store)
        .await
        .unwrap();

    assert_eq!(position_store.active_count(), 1);
    assert!(position_store.has_open_position("BTCUSDT"));

    // Execute exit signal
    let exit_signal = trading_bot::strategy::signals::Signal {
        symbol: "BTCUSDT".to_string(),
        action: SignalAction::Exit,
        basis_pct: dec!(0.03),
        reason: "test exit".to_string(),
    };

    order_manager
        .execute_signal(&exit_signal, &book, &mut position_store)
        .await
        .unwrap();

    assert_eq!(position_store.active_count(), 0);
}

#[tokio::test]
async fn test_circuit_breaker_blocks_trading() {
    let risk_config = RiskConfig {
        max_total_exposure_usdt: dec!(10000),
        max_drawdown_pct: dec!(5),
        circuit_breaker_loss_usdt: dec!(100),
        max_positions: 5,
    };

    let risk_manager = RiskManager::new(&risk_config);
    let store = PositionStore::new();

    // Record large loss to trip circuit breaker
    risk_manager.record_pnl(dec!(-200));

    let signal = trading_bot::strategy::signals::Signal {
        symbol: "BTCUSDT".to_string(),
        action: SignalAction::Enter,
        basis_pct: dec!(0.6),
        reason: "test".to_string(),
    };

    let decision = risk_manager.check(&signal, &store, dec!(1000));
    assert!(matches!(decision, RiskDecision::Rejected(_)));
}
