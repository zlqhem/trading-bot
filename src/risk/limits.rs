use rust_decimal::Decimal;
use tracing::info;

use crate::config::RiskConfig;
use crate::execution::position::PositionStore;
use crate::strategy::signals::Signal;

use super::circuit_breaker::CircuitBreaker;

pub struct RiskManager {
    max_total_exposure: Decimal,
    max_positions: usize,
    circuit_breaker: CircuitBreaker,
}

#[derive(Debug)]
pub enum RiskDecision {
    Allowed,
    Rejected(String),
}

impl RiskManager {
    pub fn new(config: &RiskConfig) -> Self {
        Self {
            max_total_exposure: config.max_total_exposure_usdt,
            max_positions: config.max_positions,
            circuit_breaker: CircuitBreaker::new(
                config.circuit_breaker_loss_usdt,
                config.max_drawdown_pct,
            ),
        }
    }

    pub fn check(
        &self,
        signal: &Signal,
        position_store: &PositionStore,
        new_exposure_usdt: Decimal,
    ) -> RiskDecision {
        // Check circuit breaker
        if self.circuit_breaker.is_tripped() {
            return RiskDecision::Rejected("Circuit breaker is tripped".to_string());
        }

        // Only check limits for entry signals
        if matches!(signal.action, crate::strategy::signals::SignalAction::Enter) {
            // Check position count
            let active_count = position_store.active_count();
            if active_count >= self.max_positions {
                return RiskDecision::Rejected(format!(
                    "Max positions reached: {active_count}/{}",
                    self.max_positions
                ));
            }

            // Check total exposure
            let current_exposure = position_store.total_exposure();
            let total_after = current_exposure + new_exposure_usdt;
            if total_after > self.max_total_exposure {
                return RiskDecision::Rejected(format!(
                    "Exposure limit: {} + {} = {} > {}",
                    current_exposure, new_exposure_usdt, total_after, self.max_total_exposure
                ));
            }
        }

        info!(signal = %signal, "Risk check passed");
        RiskDecision::Allowed
    }

    pub fn record_pnl(&self, pnl: Decimal) {
        self.circuit_breaker.record_pnl(pnl);
    }

    pub fn is_circuit_breaker_tripped(&self) -> bool {
        self.circuit_breaker.is_tripped()
    }

    pub fn reset_circuit_breaker(&self) {
        self.circuit_breaker.reset();
    }
}
