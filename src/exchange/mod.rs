pub mod binance;
pub mod paper;

use anyhow::Result;
use async_trait::async_trait;
use rust_decimal::Decimal;

use self::binance::models::{
    AccountInfo, ExchangeInfo, FuturesAccountInfo, FuturesExchangeInfo, OrderRequest, OrderResponse,
};

#[async_trait]
pub trait ExchangeClient: Send + Sync {
    // Market data (read-only)
    async fn get_spot_exchange_info(&self) -> Result<ExchangeInfo>;
    async fn get_futures_exchange_info(&self) -> Result<FuturesExchangeInfo>;
    async fn get_spot_account(&self) -> Result<AccountInfo>;
    async fn get_futures_account(&self) -> Result<FuturesAccountInfo>;
    async fn get_server_time(&self) -> Result<u64>;

    // Orders
    async fn place_spot_order(&self, order: &OrderRequest) -> Result<OrderResponse>;
    async fn place_futures_order(&self, order: &OrderRequest) -> Result<OrderResponse>;
    async fn cancel_spot_order(&self, symbol: &str, order_id: u64) -> Result<()>;
    async fn cancel_futures_order(&self, symbol: &str, order_id: u64) -> Result<()>;

    // Info
    fn is_paper(&self) -> bool;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Market {
    Spot,
    Futures,
}

impl std::fmt::Display for Market {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Market::Spot => write!(f, "SPOT"),
            Market::Futures => write!(f, "FUTURES"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TickerData {
    pub symbol: String,
    pub market: Market,
    pub best_bid: Decimal,
    pub best_ask: Decimal,
    pub timestamp: u64,
}

#[derive(Debug, Clone)]
pub struct MarkPriceData {
    pub symbol: String,
    pub mark_price: Decimal,
    pub funding_rate: Decimal,
    pub next_funding_time: u64,
    pub timestamp: u64,
}

#[derive(Debug, Clone)]
pub enum MarketEvent {
    SpotTicker(TickerData),
    FuturesTicker(TickerData),
    MarkPrice(MarkPriceData),
}
