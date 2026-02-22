use anyhow::Result;
use async_trait::async_trait;
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;
use tracing::info;

use super::binance::models::*;
use super::ExchangeClient;

#[derive(Debug)]
pub struct PaperExchange {
    state: Arc<Mutex<PaperState>>,
}

#[derive(Debug)]
struct PaperState {
    next_order_id: u64,
    spot_balances: HashMap<String, Decimal>,
    futures_wallet_balance: Decimal,
    futures_positions: HashMap<String, PaperFuturesPosition>,
    spot_orders: Vec<OrderResponse>,
    futures_orders: Vec<OrderResponse>,
}

#[derive(Debug, Clone)]
struct PaperFuturesPosition {
    symbol: String,
    position_amt: Decimal,
    entry_price: Decimal,
}

impl PaperExchange {
    pub fn new(initial_usdt: Decimal) -> Self {
        let mut spot_balances = HashMap::new();
        spot_balances.insert("USDT".to_string(), initial_usdt);

        Self {
            state: Arc::new(Mutex::new(PaperState {
                next_order_id: 1,
                spot_balances,
                futures_wallet_balance: initial_usdt,
                futures_positions: HashMap::new(),
                spot_orders: Vec::new(),
                futures_orders: Vec::new(),
            })),
        }
    }

    fn make_order_response(
        order_id: u64,
        order: &OrderRequest,
        fill_price: Decimal,
    ) -> OrderResponse {
        OrderResponse {
            symbol: order.symbol.clone(),
            order_id,
            client_order_id: None,
            status: OrderStatus::Filled,
            side: order.side.clone(),
            order_type: order.order_type.clone(),
            price: fill_price,
            orig_qty: order.quantity,
            executed_qty: order.quantity,
            avg_price: fill_price,
        }
    }
}

#[async_trait]
impl ExchangeClient for PaperExchange {
    async fn get_spot_exchange_info(&self) -> Result<ExchangeInfo> {
        Ok(ExchangeInfo {
            symbols: vec![
                SymbolInfo {
                    symbol: "BTCUSDT".to_string(),
                    status: "TRADING".to_string(),
                    base_asset: "BTC".to_string(),
                    quote_asset: "USDT".to_string(),
                    filters: vec![],
                },
                SymbolInfo {
                    symbol: "ETHUSDT".to_string(),
                    status: "TRADING".to_string(),
                    base_asset: "ETH".to_string(),
                    quote_asset: "USDT".to_string(),
                    filters: vec![],
                },
            ],
        })
    }

    async fn get_futures_exchange_info(&self) -> Result<FuturesExchangeInfo> {
        Ok(FuturesExchangeInfo {
            symbols: vec![
                FuturesSymbolInfo {
                    symbol: "BTCUSDT".to_string(),
                    status: Some("TRADING".to_string()),
                    contract_type: Some("PERPETUAL".to_string()),
                    base_asset: "BTC".to_string(),
                    quote_asset: "USDT".to_string(),
                    filters: vec![],
                },
                FuturesSymbolInfo {
                    symbol: "ETHUSDT".to_string(),
                    status: Some("TRADING".to_string()),
                    contract_type: Some("PERPETUAL".to_string()),
                    base_asset: "ETH".to_string(),
                    quote_asset: "USDT".to_string(),
                    filters: vec![],
                },
            ],
        })
    }

    async fn get_spot_account(&self) -> Result<AccountInfo> {
        let state = self.state.lock().await;
        let balances = state
            .spot_balances
            .iter()
            .map(|(asset, free)| Balance {
                asset: asset.clone(),
                free: *free,
                locked: dec!(0),
            })
            .collect();
        Ok(AccountInfo { balances })
    }

    async fn get_futures_account(&self) -> Result<FuturesAccountInfo> {
        let state = self.state.lock().await;
        let positions = state
            .futures_positions
            .values()
            .map(|p| FuturesPosition {
                symbol: p.symbol.clone(),
                position_amt: p.position_amt,
                entry_price: p.entry_price,
                unrealized_profit: dec!(0),
                position_side: PositionSide::Both,
            })
            .collect();

        Ok(FuturesAccountInfo {
            total_wallet_balance: state.futures_wallet_balance,
            total_unrealized_profit: dec!(0),
            total_margin_balance: state.futures_wallet_balance,
            available_balance: state.futures_wallet_balance,
            positions,
            assets: vec![FuturesAsset {
                asset: "USDT".to_string(),
                wallet_balance: state.futures_wallet_balance,
                available_balance: state.futures_wallet_balance,
            }],
        })
    }

    async fn get_server_time(&self) -> Result<u64> {
        Ok(chrono::Utc::now().timestamp_millis() as u64)
    }

    async fn place_spot_order(&self, order: &OrderRequest) -> Result<OrderResponse> {
        let mut state = self.state.lock().await;
        let order_id = state.next_order_id;
        state.next_order_id += 1;

        let fill_price = order.price.unwrap_or(dec!(0));
        let cost = fill_price * order.quantity;

        // Update balances
        let base_asset = order.symbol.trim_end_matches("USDT").to_string();
        match order.side {
            OrderSide::Buy => {
                let usdt = state.spot_balances.entry("USDT".to_string()).or_insert(dec!(0));
                *usdt -= cost;
                let base = state.spot_balances.entry(base_asset).or_insert(dec!(0));
                *base += order.quantity;
            }
            OrderSide::Sell => {
                let base = state.spot_balances.entry(base_asset).or_insert(dec!(0));
                *base -= order.quantity;
                let usdt = state.spot_balances.entry("USDT".to_string()).or_insert(dec!(0));
                *usdt += cost;
            }
        }

        let resp = Self::make_order_response(order_id, order, fill_price);
        info!(
            order_id = order_id,
            symbol = %order.symbol,
            side = %order.side,
            qty = %order.quantity,
            price = %fill_price,
            "[PAPER] Spot order filled"
        );
        state.spot_orders.push(resp.clone());
        Ok(resp)
    }

    async fn place_futures_order(&self, order: &OrderRequest) -> Result<OrderResponse> {
        let mut state = self.state.lock().await;
        let order_id = state.next_order_id;
        state.next_order_id += 1;

        let fill_price = order.price.unwrap_or(dec!(0));

        // Update futures position
        let position = state
            .futures_positions
            .entry(order.symbol.clone())
            .or_insert(PaperFuturesPosition {
                symbol: order.symbol.clone(),
                position_amt: dec!(0),
                entry_price: dec!(0),
            });

        match order.side {
            OrderSide::Sell => {
                // Short position
                position.position_amt -= order.quantity;
                position.entry_price = fill_price;
            }
            OrderSide::Buy => {
                // Close short / go long
                position.position_amt += order.quantity;
                position.entry_price = fill_price;
            }
        }

        // Clean up zero positions
        if position.position_amt == dec!(0) {
            state.futures_positions.remove(&order.symbol);
        }

        let resp = Self::make_order_response(order_id, order, fill_price);
        info!(
            order_id = order_id,
            symbol = %order.symbol,
            side = %order.side,
            qty = %order.quantity,
            price = %fill_price,
            "[PAPER] Futures order filled"
        );
        state.futures_orders.push(resp.clone());
        Ok(resp)
    }

    async fn cancel_spot_order(&self, symbol: &str, order_id: u64) -> Result<()> {
        info!(
            symbol = symbol,
            order_id = order_id,
            "[PAPER] Spot order cancelled"
        );
        Ok(())
    }

    async fn cancel_futures_order(&self, symbol: &str, order_id: u64) -> Result<()> {
        info!(
            symbol = symbol,
            order_id = order_id,
            "[PAPER] Futures order cancelled"
        );
        Ok(())
    }

    fn is_paper(&self) -> bool {
        true
    }
}
