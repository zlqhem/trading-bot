use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use std::collections::HashMap;

use crate::execution::position::PositionStore;
use crate::market_data::order_book::OrderBookTracker;

#[derive(Debug, Clone)]
pub struct PnlSnapshot {
    pub total_realized: Decimal,
    pub total_unrealized: Decimal,
    pub total_pnl: Decimal,
    pub per_symbol: HashMap<String, SymbolPnl>,
    pub trade_count: usize,
    pub win_count: usize,
    pub loss_count: usize,
}

#[derive(Debug, Clone)]
pub struct SymbolPnl {
    pub realized: Decimal,
    pub unrealized: Decimal,
}

#[derive(Debug)]
pub struct PnlTracker {
    realized_by_symbol: HashMap<String, Decimal>,
    trade_count: usize,
    win_count: usize,
    loss_count: usize,
}

impl PnlTracker {
    pub fn new() -> Self {
        Self {
            realized_by_symbol: HashMap::new(),
            trade_count: 0,
            win_count: 0,
            loss_count: 0,
        }
    }

    pub fn record_trade(&mut self, symbol: &str, realized_pnl: Decimal) {
        *self
            .realized_by_symbol
            .entry(symbol.to_string())
            .or_insert(dec!(0)) += realized_pnl;

        self.trade_count += 1;
        if realized_pnl > dec!(0) {
            self.win_count += 1;
        } else if realized_pnl < dec!(0) {
            self.loss_count += 1;
        }
    }

    pub fn snapshot(
        &self,
        store: &PositionStore,
        book: &OrderBookTracker,
    ) -> PnlSnapshot {
        let mut per_symbol = HashMap::new();
        let mut total_unrealized = dec!(0);

        // Calculate unrealized PnL for open positions
        for pos in store.active_positions() {
            let unrealized = match (book.get_spot(&pos.symbol), book.get_futures(&pos.symbol)) {
                (Some(spot), Some(futures)) => {
                    pos.unrealized_pnl(spot.mid_price, futures.mid_price)
                }
                _ => dec!(0),
            };
            total_unrealized += unrealized;

            per_symbol
                .entry(pos.symbol.clone())
                .or_insert(SymbolPnl {
                    realized: dec!(0),
                    unrealized: dec!(0),
                })
                .unrealized = unrealized;
        }

        // Add realized PnL
        let mut total_realized = dec!(0);
        for (symbol, realized) in &self.realized_by_symbol {
            total_realized += realized;
            per_symbol
                .entry(symbol.clone())
                .or_insert(SymbolPnl {
                    realized: dec!(0),
                    unrealized: dec!(0),
                })
                .realized = *realized;
        }

        PnlSnapshot {
            total_realized,
            total_unrealized,
            total_pnl: total_realized + total_unrealized,
            per_symbol,
            trade_count: self.trade_count,
            win_count: self.win_count,
            loss_count: self.loss_count,
        }
    }
}

impl Default for PnlTracker {
    fn default() -> Self {
        Self::new()
    }
}
