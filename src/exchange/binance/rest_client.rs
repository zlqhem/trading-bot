use anyhow::{Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use tracing::{debug, warn};

use crate::config::ExchangeConfig;
use crate::exchange::ExchangeClient;

use super::auth::build_signed_query;
use super::models::*;
use super::rate_limiter::RateLimiter;

#[derive(Debug, Clone)]
pub struct BinanceRestClient {
    client: Client,
    config: ExchangeConfig,
    spot_limiter: RateLimiter,
    futures_limiter: RateLimiter,
}

impl BinanceRestClient {
    pub fn new(config: ExchangeConfig) -> Result<Self> {
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .context("Failed to build HTTP client")?;

        Ok(Self {
            client,
            config,
            spot_limiter: RateLimiter::new(1200),    // Binance spot limit
            futures_limiter: RateLimiter::new(1200),  // Binance futures limit
        })
    }

    fn timestamp_ms() -> u64 {
        chrono::Utc::now().timestamp_millis() as u64
    }

    async fn signed_get(&self, base_url: &str, path: &str, params: &str) -> Result<String> {
        let timestamp = Self::timestamp_ms();
        let query = build_signed_query(&self.config.secret_key, params, timestamp);
        let url = format!("{base_url}{path}?{query}");

        debug!(url = %url, "Signed GET request");

        let resp = self
            .client
            .get(&url)
            .header("X-MBX-APIKEY", &self.config.api_key)
            .send()
            .await
            .context("HTTP request failed")?;

        let status = resp.status();
        let body = resp.text().await.context("Failed to read response body")?;

        if !status.is_success() {
            warn!(status = %status, body = %body, "API error");
            anyhow::bail!("API error {status}: {body}");
        }

        Ok(body)
    }

    async fn signed_post(&self, base_url: &str, path: &str, params: &str) -> Result<String> {
        let timestamp = Self::timestamp_ms();
        let query = build_signed_query(&self.config.secret_key, params, timestamp);
        let url = format!("{base_url}{path}");

        debug!(url = %url, "Signed POST request");

        let resp = self
            .client
            .post(&url)
            .header("X-MBX-APIKEY", &self.config.api_key)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(query)
            .send()
            .await
            .context("HTTP request failed")?;

        let status = resp.status();
        let body = resp.text().await.context("Failed to read response body")?;

        if !status.is_success() {
            warn!(status = %status, body = %body, "API error");
            anyhow::bail!("API error {status}: {body}");
        }

        Ok(body)
    }

    async fn public_get(&self, base_url: &str, path: &str) -> Result<String> {
        let url = format!("{base_url}{path}");
        let resp = self
            .client
            .get(&url)
            .send()
            .await
            .context("HTTP request failed")?;

        let status = resp.status();
        let body = resp.text().await.context("Failed to read response body")?;

        if !status.is_success() {
            anyhow::bail!("API error {status}: {body}");
        }

        Ok(body)
    }

    fn build_order_params(order: &OrderRequest) -> String {
        let mut params = format!(
            "symbol={}&side={}&type={}&quantity={}",
            order.symbol, order.side, order.order_type, order.quantity,
        );

        if let Some(ref price) = order.price {
            params.push_str(&format!("&price={price}"));
        }

        if let Some(ref tif) = order.time_in_force {
            params.push_str(&format!("&timeInForce={tif}"));
        }

        if let Some(ref ps) = order.position_side {
            params.push_str(&format!("&positionSide={ps}"));
        }

        params
    }
}

#[async_trait]
impl ExchangeClient for BinanceRestClient {
    async fn get_spot_exchange_info(&self) -> Result<ExchangeInfo> {
        self.spot_limiter.acquire().await;
        let body = self
            .public_get(&self.config.spot_rest_url, "/api/v3/exchangeInfo")
            .await?;
        serde_json::from_str(&body).context("Failed to parse spot exchange info")
    }

    async fn get_futures_exchange_info(&self) -> Result<FuturesExchangeInfo> {
        self.futures_limiter.acquire().await;
        let body = self
            .public_get(&self.config.futures_rest_url, "/fapi/v1/exchangeInfo")
            .await?;
        serde_json::from_str(&body).context("Failed to parse futures exchange info")
    }

    async fn get_spot_account(&self) -> Result<AccountInfo> {
        self.spot_limiter.acquire().await;
        let params = format!("recvWindow={}", self.config.recv_window);
        let body = self
            .signed_get(&self.config.spot_rest_url, "/api/v3/account", &params)
            .await?;
        serde_json::from_str(&body).context("Failed to parse spot account info")
    }

    async fn get_futures_account(&self) -> Result<FuturesAccountInfo> {
        self.futures_limiter.acquire().await;
        let params = format!("recvWindow={}", self.config.recv_window);
        let body = self
            .signed_get(&self.config.futures_rest_url, "/fapi/v2/account", &params)
            .await?;
        serde_json::from_str(&body).context("Failed to parse futures account info")
    }

    async fn get_server_time(&self) -> Result<u64> {
        self.spot_limiter.acquire().await;
        let body = self
            .public_get(&self.config.spot_rest_url, "/api/v3/time")
            .await?;
        let st: ServerTime =
            serde_json::from_str(&body).context("Failed to parse server time")?;
        Ok(st.server_time)
    }

    async fn place_spot_order(&self, order: &OrderRequest) -> Result<OrderResponse> {
        self.spot_limiter.acquire().await;
        let params = Self::build_order_params(order);
        let body = self
            .signed_post(&self.config.spot_rest_url, "/api/v3/order", &params)
            .await?;
        serde_json::from_str(&body).context("Failed to parse spot order response")
    }

    async fn place_futures_order(&self, order: &OrderRequest) -> Result<OrderResponse> {
        self.futures_limiter.acquire().await;
        let params = Self::build_order_params(order);
        let body = self
            .signed_post(&self.config.futures_rest_url, "/fapi/v1/order", &params)
            .await?;
        serde_json::from_str(&body).context("Failed to parse futures order response")
    }

    async fn cancel_spot_order(&self, symbol: &str, order_id: u64) -> Result<()> {
        self.spot_limiter.acquire().await;
        let params = format!(
            "symbol={symbol}&orderId={order_id}&recvWindow={}",
            self.config.recv_window
        );
        self.signed_post(&self.config.spot_rest_url, "/api/v3/order", &params)
            .await?;
        Ok(())
    }

    async fn cancel_futures_order(&self, symbol: &str, order_id: u64) -> Result<()> {
        self.futures_limiter.acquire().await;
        let params = format!(
            "symbol={symbol}&orderId={order_id}&recvWindow={}",
            self.config.recv_window
        );
        self.signed_post(&self.config.futures_rest_url, "/fapi/v1/order", &params)
            .await?;
        Ok(())
    }

    fn is_paper(&self) -> bool {
        false
    }
}
