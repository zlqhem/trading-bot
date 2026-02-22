use anyhow::{Context, Result};
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use std::sync::Arc;
use tracing::{error, info, warn};
use uuid::Uuid;

use crate::config::StrategyConfig;
use crate::exchange::binance::models::*;
use crate::exchange::ExchangeClient;
use crate::execution::position::{Position, PositionStatus, PositionStore};
use crate::market_data::order_book::OrderBookTracker;
use crate::strategy::signals::{Signal, SignalAction};

pub struct OrderManager {
    client: Arc<dyn ExchangeClient>,
    position_size_usdt: Decimal,
}

impl OrderManager {
    pub fn new(client: Arc<dyn ExchangeClient>, config: &StrategyConfig) -> Self {
        Self {
            client,
            position_size_usdt: config.position_size_usdt,
        }
    }

    pub async fn execute_signal(
        &self,
        signal: &Signal,
        book: &OrderBookTracker,
        store: &mut PositionStore,
    ) -> Result<()> {
        match signal.action {
            SignalAction::Enter => self.execute_entry(signal, book, store).await,
            SignalAction::Exit | SignalAction::StopLoss => {
                self.execute_exit(signal, book, store).await
            }
        }
    }

    async fn execute_entry(
        &self,
        signal: &Signal,
        book: &OrderBookTracker,
        store: &mut PositionStore,
    ) -> Result<()> {
        let spot = book
            .get_spot(&signal.symbol)
            .context("No spot book data")?;
        let futures = book
            .get_futures(&signal.symbol)
            .context("No futures book data")?;

        // Calculate quantity from USDT size
        let quantity = self.position_size_usdt / spot.best_ask;

        info!(
            symbol = %signal.symbol,
            quantity = %quantity,
            spot_ask = %spot.best_ask,
            futures_bid = %futures.best_bid,
            "Executing entry: spot BUY + futures SELL"
        );

        // Build orders
        let spot_order = OrderRequest {
            symbol: signal.symbol.clone(),
            side: OrderSide::Buy,
            order_type: OrderType::Limit,
            quantity,
            price: Some(spot.best_ask),
            time_in_force: Some(TimeInForce::Ioc),
            position_side: None,
        };

        let futures_order = OrderRequest {
            symbol: signal.symbol.clone(),
            side: OrderSide::Sell,
            order_type: OrderType::Limit,
            quantity,
            price: Some(futures.best_bid),
            time_in_force: Some(TimeInForce::Ioc),
            position_side: Some(PositionSide::Short),
        };

        // Execute both legs simultaneously
        let (spot_result, futures_result) = tokio::join!(
            self.client.place_spot_order(&spot_order),
            self.client.place_futures_order(&futures_order),
        );

        match (spot_result, futures_result) {
            (Ok(spot_resp), Ok(futures_resp)) => {
                // Both filled — record position
                if spot_resp.status == OrderStatus::Filled
                    && futures_resp.status == OrderStatus::Filled
                {
                    let position = Position {
                        id: Uuid::new_v4(),
                        symbol: signal.symbol.clone(),
                        quantity: spot_resp.executed_qty,
                        spot_entry_price: spot_resp.avg_price,
                        futures_entry_price: futures_resp.avg_price,
                        entry_basis_pct: signal.basis_pct,
                        spot_order_id: spot_resp.order_id,
                        futures_order_id: futures_resp.order_id,
                        opened_at: chrono::Utc::now(),
                        status: PositionStatus::Open,
                        realized_pnl: None,
                        closed_at: None,
                    };
                    let id = store.open(position);
                    info!(position_id = %id, "Position opened successfully");
                } else {
                    warn!(
                        spot_status = ?spot_resp.status,
                        futures_status = ?futures_resp.status,
                        "Orders not fully filled, attempting unwind"
                    );
                    self.unwind_partial(&signal.symbol, &spot_resp, &futures_resp)
                        .await;
                }
            }
            (Ok(spot_resp), Err(futures_err)) => {
                // Spot filled but futures failed — unwind spot
                error!(error = %futures_err, "Futures leg failed, unwinding spot");
                self.unwind_spot(&signal.symbol, &spot_resp).await;
            }
            (Err(spot_err), Ok(futures_resp)) => {
                // Futures filled but spot failed — unwind futures
                error!(error = %spot_err, "Spot leg failed, unwinding futures");
                self.unwind_futures(&signal.symbol, &futures_resp).await;
            }
            (Err(spot_err), Err(futures_err)) => {
                // Both failed — no exposure
                error!(
                    spot_error = %spot_err,
                    futures_error = %futures_err,
                    "Both legs failed, no exposure"
                );
            }
        }

        Ok(())
    }

    async fn execute_exit(
        &self,
        signal: &Signal,
        _book: &OrderBookTracker,
        store: &mut PositionStore,
    ) -> Result<()> {
        let position = store
            .get_by_symbol(&signal.symbol)
            .context("No open position for symbol")?
            .clone();

        info!(
            symbol = %signal.symbol,
            position_id = %position.id,
            quantity = %position.quantity,
            "Executing exit: spot SELL + futures BUY"
        );

        // Market orders for exit
        let spot_order = OrderRequest {
            symbol: signal.symbol.clone(),
            side: OrderSide::Sell,
            order_type: OrderType::Market,
            quantity: position.quantity,
            price: None,
            time_in_force: None,
            position_side: None,
        };

        let futures_order = OrderRequest {
            symbol: signal.symbol.clone(),
            side: OrderSide::Buy,
            order_type: OrderType::Market,
            quantity: position.quantity,
            price: None,
            time_in_force: None,
            position_side: Some(PositionSide::Short),
        };

        let (spot_result, futures_result) = tokio::join!(
            self.client.place_spot_order(&spot_order),
            self.client.place_futures_order(&futures_order),
        );

        match (spot_result, futures_result) {
            (Ok(spot_resp), Ok(futures_resp)) => {
                let spot_pnl =
                    (spot_resp.avg_price - position.spot_entry_price) * position.quantity;
                let futures_pnl =
                    (position.futures_entry_price - futures_resp.avg_price) * position.quantity;
                let total_pnl = spot_pnl + futures_pnl;

                store.close(&position.id, total_pnl);
                info!(
                    position_id = %position.id,
                    spot_pnl = %spot_pnl,
                    futures_pnl = %futures_pnl,
                    total_pnl = %total_pnl,
                    "Position closed"
                );
            }
            (spot_result, futures_result) => {
                // Log partial failures but position remains
                if let Err(e) = &spot_result {
                    error!(error = %e, "Exit spot leg failed");
                }
                if let Err(e) = &futures_result {
                    error!(error = %e, "Exit futures leg failed");
                }
                warn!("Exit partially failed — manual intervention may be needed");
            }
        }

        Ok(())
    }

    async fn unwind_spot(&self, symbol: &str, spot_resp: &OrderResponse) {
        if spot_resp.executed_qty > dec!(0) {
            let unwind = OrderRequest {
                symbol: symbol.to_string(),
                side: OrderSide::Sell,
                order_type: OrderType::Market,
                quantity: spot_resp.executed_qty,
                price: None,
                time_in_force: None,
                position_side: None,
            };
            match self.client.place_spot_order(&unwind).await {
                Ok(_) => info!("Spot unwind successful"),
                Err(e) => error!(error = %e, "Spot unwind FAILED — manual intervention needed"),
            }
        }
    }

    async fn unwind_futures(&self, symbol: &str, futures_resp: &OrderResponse) {
        if futures_resp.executed_qty > dec!(0) {
            let unwind = OrderRequest {
                symbol: symbol.to_string(),
                side: OrderSide::Buy,
                order_type: OrderType::Market,
                quantity: futures_resp.executed_qty,
                price: None,
                time_in_force: None,
                position_side: Some(PositionSide::Short),
            };
            match self.client.place_futures_order(&unwind).await {
                Ok(_) => info!("Futures unwind successful"),
                Err(e) => error!(error = %e, "Futures unwind FAILED — manual intervention needed"),
            }
        }
    }

    async fn unwind_partial(
        &self,
        symbol: &str,
        spot_resp: &OrderResponse,
        futures_resp: &OrderResponse,
    ) {
        // If either side has a fill, unwind it
        if spot_resp.executed_qty > dec!(0) && futures_resp.executed_qty == dec!(0) {
            self.unwind_spot(symbol, spot_resp).await;
        } else if futures_resp.executed_qty > dec!(0) && spot_resp.executed_qty == dec!(0) {
            self.unwind_futures(symbol, futures_resp).await;
        }
        // If both partially filled with different quantities, unwind the excess
    }
}
