use rust_decimal::Decimal;
use std::collections::HashMap;
use tracing::debug;

use crate::exchange::MarkPriceData;

#[derive(Debug, Clone)]
pub struct FundingInfo {
    pub symbol: String,
    pub funding_rate: Decimal,
    pub mark_price: Decimal,
    pub next_funding_time: u64,
    pub last_update: u64,
}

#[derive(Debug)]
pub struct FundingTracker {
    latest: HashMap<String, FundingInfo>,
}

impl FundingTracker {
    pub fn new() -> Self {
        Self {
            latest: HashMap::new(),
        }
    }

    pub fn update(&mut self, data: &MarkPriceData) {
        let info = FundingInfo {
            symbol: data.symbol.clone(),
            funding_rate: data.funding_rate,
            mark_price: data.mark_price,
            next_funding_time: data.next_funding_time,
            last_update: data.timestamp,
        };

        debug!(
            symbol = %data.symbol,
            funding_rate = %data.funding_rate,
            mark_price = %data.mark_price,
            "Funding rate update"
        );

        self.latest.insert(data.symbol.clone(), info);
    }

    pub fn get(&self, symbol: &str) -> Option<&FundingInfo> {
        self.latest.get(symbol)
    }
}

impl Default for FundingTracker {
    fn default() -> Self {
        Self::new()
    }
}
