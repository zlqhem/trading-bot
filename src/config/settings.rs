use anyhow::{Context, Result};
use rust_decimal::Decimal;
use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
pub struct AppConfig {
    pub mode: ModeConfig,
    pub exchange: ExchangeConfig,
    pub strategy: StrategyConfig,
    pub risk: RiskConfig,
    pub metrics: MetricsConfig,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModeConfig {
    pub trading_mode: TradingMode,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub enum TradingMode {
    Paper,
    Live,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ExchangeConfig {
    pub api_key: String,
    pub secret_key: String,
    pub spot_rest_url: String,
    pub futures_rest_url: String,
    pub spot_ws_url: String,
    pub futures_ws_url: String,
    pub recv_window: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StrategyConfig {
    pub symbols: Vec<String>,
    pub entry_basis_threshold_pct: Decimal,
    pub exit_basis_threshold_pct: Decimal,
    pub stop_loss_basis_pct: Decimal,
    pub position_size_usdt: Decimal,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RiskConfig {
    pub max_total_exposure_usdt: Decimal,
    pub max_drawdown_pct: Decimal,
    pub circuit_breaker_loss_usdt: Decimal,
    pub max_positions: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MetricsConfig {
    pub report_interval_secs: u64,
}

impl AppConfig {
    pub fn load(config_path: Option<&str>) -> Result<Self> {
        let builder = config::Config::builder()
            .add_source(config::File::from(Path::new("config/default.toml")))
            .add_source(
                config::File::from(Path::new(config_path.unwrap_or("config/default.toml")))
                    .required(false),
            )
            .add_source(
                config::Environment::with_prefix("TRADING_BOT")
                    .separator("__")
                    .try_parsing(true),
            );

        let config = builder.build().context("Failed to build configuration")?;

        config
            .try_deserialize::<AppConfig>()
            .context("Failed to deserialize configuration")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_load_default_config() {
        let config = AppConfig::load(None).expect("Failed to load default config");
        assert_eq!(config.mode.trading_mode, TradingMode::Paper);
        assert!(!config.strategy.symbols.is_empty());
    }
}
