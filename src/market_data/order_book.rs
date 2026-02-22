use rust_decimal::Decimal;
use std::collections::HashMap;

use crate::exchange::{Market, TickerData};

#[derive(Debug, Clone)]
pub struct TopOfBook {
    pub best_bid: Decimal,
    pub best_ask: Decimal,
    pub mid_price: Decimal,
    pub timestamp: u64,
}

#[derive(Debug)]
pub struct OrderBookTracker {
    spot: HashMap<String, TopOfBook>,
    futures: HashMap<String, TopOfBook>,
}

impl OrderBookTracker {
    pub fn new() -> Self {
        Self {
            spot: HashMap::new(),
            futures: HashMap::new(),
        }
    }

    pub fn update(&mut self, ticker: &TickerData) {
        let two = Decimal::from(2);
        let top = TopOfBook {
            best_bid: ticker.best_bid,
            best_ask: ticker.best_ask,
            mid_price: (ticker.best_bid + ticker.best_ask) / two,
            timestamp: ticker.timestamp,
        };

        match ticker.market {
            Market::Spot => {
                self.spot.insert(ticker.symbol.clone(), top);
            }
            Market::Futures => {
                self.futures.insert(ticker.symbol.clone(), top);
            }
        }
    }

    pub fn get_spot(&self, symbol: &str) -> Option<&TopOfBook> {
        self.spot.get(symbol)
    }

    pub fn get_futures(&self, symbol: &str) -> Option<&TopOfBook> {
        self.futures.get(symbol)
    }
}

impl Default for OrderBookTracker {
    fn default() -> Self {
        Self::new()
    }
}
