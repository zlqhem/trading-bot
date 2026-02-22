use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use std::collections::HashMap;
use tracing::debug;

use super::order_book::OrderBookTracker;

#[derive(Debug, Clone)]
pub struct BasisData {
    pub symbol: String,
    pub spot_mid: Decimal,
    pub futures_mid: Decimal,
    pub basis: Decimal,
    pub basis_pct: Decimal,
    pub timestamp: u64,
}

#[derive(Debug)]
pub struct BasisTracker {
    latest: HashMap<String, BasisData>,
}

impl BasisTracker {
    pub fn new() -> Self {
        Self {
            latest: HashMap::new(),
        }
    }

    pub fn update(&mut self, symbol: &str, book: &OrderBookTracker) -> Option<BasisData> {
        let spot = book.get_spot(symbol)?;
        let futures = book.get_futures(symbol)?;

        if spot.mid_price == dec!(0) {
            return None;
        }

        let basis = futures.mid_price - spot.mid_price;
        let basis_pct = (basis / spot.mid_price) * dec!(100);
        let timestamp = spot.timestamp.max(futures.timestamp);

        let data = BasisData {
            symbol: symbol.to_string(),
            spot_mid: spot.mid_price,
            futures_mid: futures.mid_price,
            basis,
            basis_pct,
            timestamp,
        };

        debug!(
            symbol = symbol,
            spot_mid = %spot.mid_price,
            futures_mid = %futures.mid_price,
            basis = %basis,
            basis_pct = %basis_pct,
            "Basis update"
        );

        self.latest.insert(symbol.to_string(), data.clone());
        Some(data)
    }

    pub fn get(&self, symbol: &str) -> Option<&BasisData> {
        self.latest.get(symbol)
    }

    pub fn all(&self) -> &HashMap<String, BasisData> {
        &self.latest
    }
}

impl Default for BasisTracker {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exchange::{Market, TickerData};

    #[test]
    fn test_basis_calculation() {
        let mut book = OrderBookTracker::new();
        let mut tracker = BasisTracker::new();

        // Add spot ticker
        book.update(&TickerData {
            symbol: "BTCUSDT".to_string(),
            market: Market::Spot,
            best_bid: dec!(50000),
            best_ask: dec!(50010),
            timestamp: 1000,
        });

        // Add futures ticker with premium
        book.update(&TickerData {
            symbol: "BTCUSDT".to_string(),
            market: Market::Futures,
            best_bid: dec!(50300),
            best_ask: dec!(50310),
            timestamp: 1001,
        });

        let basis = tracker.update("BTCUSDT", &book).unwrap();
        assert!(basis.basis > dec!(0));
        assert!(basis.basis_pct > dec!(0));
        // Futures mid (50305) - Spot mid (50005) = 300
        assert_eq!(basis.basis, dec!(300));
    }
}
