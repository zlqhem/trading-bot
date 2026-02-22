use rust_decimal::Decimal;
use tracing::info;

use crate::config::StrategyConfig;
use crate::market_data::basis::BasisData;
use crate::market_data::funding::FundingInfo;

use super::signals::{Signal, SignalAction};
use super::Strategy;

pub struct BasisArbStrategy {
    entry_threshold: Decimal,
    exit_threshold: Decimal,
    stop_loss_threshold: Decimal,
}

impl BasisArbStrategy {
    pub fn new(config: &StrategyConfig) -> Self {
        Self {
            entry_threshold: config.entry_basis_threshold_pct,
            exit_threshold: config.exit_basis_threshold_pct,
            stop_loss_threshold: config.stop_loss_basis_pct,
        }
    }
}

impl Strategy for BasisArbStrategy {
    fn evaluate(
        &self,
        basis: &BasisData,
        _funding: Option<&FundingInfo>,
        has_position: bool,
    ) -> Option<Signal> {
        let basis_pct = basis.basis_pct;

        if has_position {
            // Check stop loss first (basis widened further)
            if basis_pct > self.stop_loss_threshold {
                info!(
                    symbol = %basis.symbol,
                    basis_pct = %basis_pct,
                    threshold = %self.stop_loss_threshold,
                    "STOP LOSS triggered"
                );
                return Some(Signal {
                    symbol: basis.symbol.clone(),
                    action: SignalAction::StopLoss,
                    basis_pct,
                    reason: format!(
                        "Basis {}% > stop_loss {}%",
                        basis_pct, self.stop_loss_threshold
                    ),
                });
            }

            // Check exit (basis converged)
            if basis_pct < self.exit_threshold {
                info!(
                    symbol = %basis.symbol,
                    basis_pct = %basis_pct,
                    threshold = %self.exit_threshold,
                    "EXIT signal"
                );
                return Some(Signal {
                    symbol: basis.symbol.clone(),
                    action: SignalAction::Exit,
                    basis_pct,
                    reason: format!(
                        "Basis {}% < exit {}%",
                        basis_pct, self.exit_threshold
                    ),
                });
            }
        } else {
            // Check entry (basis is wide enough)
            if basis_pct > self.entry_threshold {
                info!(
                    symbol = %basis.symbol,
                    basis_pct = %basis_pct,
                    threshold = %self.entry_threshold,
                    "ENTRY signal"
                );
                return Some(Signal {
                    symbol: basis.symbol.clone(),
                    action: SignalAction::Enter,
                    basis_pct,
                    reason: format!(
                        "Basis {}% > entry {}%",
                        basis_pct, self.entry_threshold
                    ),
                });
            }
        }

        None
    }

    fn name(&self) -> &str {
        "BasisArbitrage"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    fn make_config() -> StrategyConfig {
        StrategyConfig {
            symbols: vec!["BTCUSDT".to_string()],
            entry_basis_threshold_pct: dec!(0.50),
            exit_basis_threshold_pct: dec!(0.05),
            stop_loss_basis_pct: dec!(2.0),
            position_size_usdt: dec!(1000),
        }
    }

    fn make_basis(basis_pct: Decimal) -> BasisData {
        BasisData {
            symbol: "BTCUSDT".to_string(),
            spot_mid: dec!(50000),
            futures_mid: dec!(50000) + (dec!(50000) * basis_pct / dec!(100)),
            basis: dec!(50000) * basis_pct / dec!(100),
            basis_pct,
            timestamp: 0,
        }
    }

    #[test]
    fn test_entry_signal() {
        let strategy = BasisArbStrategy::new(&make_config());
        let basis = make_basis(dec!(0.60));
        let signal = strategy.evaluate(&basis, None, false);
        assert!(signal.is_some());
        assert!(matches!(signal.unwrap().action, SignalAction::Enter));
    }

    #[test]
    fn test_no_entry_below_threshold() {
        let strategy = BasisArbStrategy::new(&make_config());
        let basis = make_basis(dec!(0.30));
        let signal = strategy.evaluate(&basis, None, false);
        assert!(signal.is_none());
    }

    #[test]
    fn test_exit_signal() {
        let strategy = BasisArbStrategy::new(&make_config());
        let basis = make_basis(dec!(0.03));
        let signal = strategy.evaluate(&basis, None, true);
        assert!(signal.is_some());
        assert!(matches!(signal.unwrap().action, SignalAction::Exit));
    }

    #[test]
    fn test_stop_loss_signal() {
        let strategy = BasisArbStrategy::new(&make_config());
        let basis = make_basis(dec!(2.5));
        let signal = strategy.evaluate(&basis, None, true);
        assert!(signal.is_some());
        assert!(matches!(signal.unwrap().action, SignalAction::StopLoss));
    }
}
