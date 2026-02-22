use futures_util::{SinkExt, StreamExt};
use tokio::sync::broadcast;
use tokio_tungstenite::{connect_async, tungstenite::Message};
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};

use crate::exchange::{MarketEvent, Market, MarkPriceData, TickerData};
use super::models::{WsBookTicker, WsMarkPrice};

pub struct BinanceWsClient {
    spot_ws_url: String,
    futures_ws_url: String,
    symbols: Vec<String>,
    tx: broadcast::Sender<MarketEvent>,
}

impl BinanceWsClient {
    pub fn new(
        spot_ws_url: String,
        futures_ws_url: String,
        symbols: Vec<String>,
        tx: broadcast::Sender<MarketEvent>,
    ) -> Self {
        Self {
            spot_ws_url,
            futures_ws_url,
            symbols,
            tx,
        }
    }

    pub async fn run(&self, cancel: CancellationToken) {
        let spot_cancel = cancel.clone();
        let futures_cancel = cancel.clone();
        let mark_cancel = cancel.clone();

        let spot_url = self.build_stream_url(&self.spot_ws_url, "bookTicker");
        let futures_url = self.build_stream_url(&self.futures_ws_url, "bookTicker");
        let mark_url = self.build_mark_price_url(&self.futures_ws_url);

        let tx1 = self.tx.clone();
        let tx2 = self.tx.clone();
        let tx3 = self.tx.clone();

        let spot_handle = tokio::spawn(async move {
            Self::stream_loop("spot_ticker", &spot_url, tx1, spot_cancel, |msg| {
                Self::parse_book_ticker(msg, Market::Spot)
            })
            .await;
        });

        let futures_handle = tokio::spawn(async move {
            Self::stream_loop("futures_ticker", &futures_url, tx2, futures_cancel, |msg| {
                Self::parse_book_ticker(msg, Market::Futures)
            })
            .await;
        });

        let mark_handle = tokio::spawn(async move {
            Self::stream_loop("mark_price", &mark_url, tx3, mark_cancel, Self::parse_mark_price)
                .await;
        });

        tokio::select! {
            _ = cancel.cancelled() => {
                info!("WebSocket client shutting down");
            }
            _ = spot_handle => {}
            _ = futures_handle => {}
            _ = mark_handle => {}
        }
    }

    fn build_stream_url(&self, base_url: &str, stream: &str) -> String {
        let streams: Vec<String> = self
            .symbols
            .iter()
            .map(|s| format!("{}@{}", s.to_lowercase(), stream))
            .collect();
        format!("{}/stream?streams={}", base_url, streams.join("/"))
    }

    fn build_mark_price_url(&self, base_url: &str) -> String {
        let streams: Vec<String> = self
            .symbols
            .iter()
            .map(|s| format!("{}@markPrice@1s", s.to_lowercase()))
            .collect();
        format!("{}/stream?streams={}", base_url, streams.join("/"))
    }

    async fn stream_loop<F>(
        name: &str,
        url: &str,
        tx: broadcast::Sender<MarketEvent>,
        cancel: CancellationToken,
        parser: F,
    ) where
        F: Fn(&str) -> Option<MarketEvent> + Send,
    {
        let mut backoff_secs = 1u64;

        loop {
            if cancel.is_cancelled() {
                return;
            }

            info!(stream = name, url = url, "Connecting WebSocket");

            match connect_async(url).await {
                Ok((ws_stream, _)) => {
                    info!(stream = name, "WebSocket connected");
                    backoff_secs = 1; // Reset backoff on successful connect

                    let (mut _write, mut read) = ws_stream.split();

                    loop {
                        tokio::select! {
                            _ = cancel.cancelled() => return,
                            msg = read.next() => {
                                match msg {
                                    Some(Ok(Message::Text(text))) => {
                                        if let Some(event) = Self::parse_combined_stream(&text, &parser) {
                                            let _ = tx.send(event);
                                        }
                                    }
                                    Some(Ok(Message::Ping(data))) => {
                                        let _ = _write.send(Message::Pong(data)).await;
                                    }
                                    Some(Ok(Message::Close(_))) => {
                                        warn!(stream = name, "WebSocket closed by server");
                                        break;
                                    }
                                    Some(Err(e)) => {
                                        error!(stream = name, error = %e, "WebSocket error");
                                        break;
                                    }
                                    None => {
                                        warn!(stream = name, "WebSocket stream ended");
                                        break;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
                Err(e) => {
                    error!(stream = name, error = %e, "WebSocket connection failed");
                }
            }

            if cancel.is_cancelled() {
                return;
            }

            warn!(
                stream = name,
                backoff_secs = backoff_secs,
                "Reconnecting WebSocket"
            );
            tokio::time::sleep(tokio::time::Duration::from_secs(backoff_secs)).await;
            backoff_secs = (backoff_secs * 2).min(60);
        }
    }

    fn parse_combined_stream<F>(text: &str, parser: &F) -> Option<MarketEvent>
    where
        F: Fn(&str) -> Option<MarketEvent>,
    {
        // Binance combined streams wrap data in {"stream":"...","data":{...}}
        let v: serde_json::Value = serde_json::from_str(text).ok()?;
        if let Some(data) = v.get("data") {
            let data_str = data.to_string();
            parser(&data_str)
        } else {
            // Direct stream (no wrapper)
            parser(text)
        }
    }

    fn parse_book_ticker(data: &str, market: Market) -> Option<MarketEvent> {
        let ticker: WsBookTicker = serde_json::from_str(data).ok()?;
        let td = TickerData {
            symbol: ticker.symbol,
            market: market.clone(),
            best_bid: ticker.best_bid_price,
            best_ask: ticker.best_ask_price,
            timestamp: chrono::Utc::now().timestamp_millis() as u64,
        };
        Some(match market {
            Market::Spot => MarketEvent::SpotTicker(td),
            Market::Futures => MarketEvent::FuturesTicker(td),
        })
    }

    fn parse_mark_price(data: &str) -> Option<MarketEvent> {
        let mp: WsMarkPrice = serde_json::from_str(data).ok()?;
        Some(MarketEvent::MarkPrice(MarkPriceData {
            symbol: mp.symbol,
            mark_price: mp.mark_price,
            funding_rate: mp.funding_rate,
            next_funding_time: mp.next_funding_time,
            timestamp: mp.event_time,
        }))
    }
}
