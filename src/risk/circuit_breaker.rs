use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tracing::{error, warn};

pub struct CircuitBreaker {
    max_loss: Decimal,
    max_drawdown_pct: Decimal,
    state: Mutex<CircuitBreakerState>,
    tripped: AtomicBool,
}

struct CircuitBreakerState {
    cumulative_pnl: Decimal,
    peak_pnl: Decimal,
}

impl CircuitBreaker {
    pub fn new(max_loss: Decimal, max_drawdown_pct: Decimal) -> Self {
        Self {
            max_loss,
            max_drawdown_pct,
            state: Mutex::new(CircuitBreakerState {
                cumulative_pnl: dec!(0),
                peak_pnl: dec!(0),
            }),
            tripped: AtomicBool::new(false),
        }
    }

    pub fn record_pnl(&self, pnl: Decimal) {
        let mut state = self.state.lock().unwrap();
        state.cumulative_pnl += pnl;

        if state.cumulative_pnl > state.peak_pnl {
            state.peak_pnl = state.cumulative_pnl;
        }

        // Check absolute loss
        if state.cumulative_pnl < -self.max_loss {
            error!(
                cumulative_pnl = %state.cumulative_pnl,
                max_loss = %self.max_loss,
                "CIRCUIT BREAKER: Max loss exceeded"
            );
            self.tripped.store(true, Ordering::SeqCst);
            return;
        }

        // Check drawdown from peak
        if state.peak_pnl > dec!(0) {
            let drawdown = state.peak_pnl - state.cumulative_pnl;
            let drawdown_pct = (drawdown / state.peak_pnl) * dec!(100);
            if drawdown_pct > self.max_drawdown_pct {
                error!(
                    drawdown_pct = %drawdown_pct,
                    max_drawdown_pct = %self.max_drawdown_pct,
                    "CIRCUIT BREAKER: Max drawdown exceeded"
                );
                self.tripped.store(true, Ordering::SeqCst);
            }
        }
    }

    pub fn is_tripped(&self) -> bool {
        self.tripped.load(Ordering::SeqCst)
    }

    pub fn reset(&self) {
        warn!("Circuit breaker reset manually");
        self.tripped.store(false, Ordering::SeqCst);
        let mut state = self.state.lock().unwrap();
        state.cumulative_pnl = dec!(0);
        state.peak_pnl = dec!(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_circuit_breaker_loss() {
        let cb = CircuitBreaker::new(dec!(100), dec!(10));
        assert!(!cb.is_tripped());

        cb.record_pnl(dec!(-50));
        assert!(!cb.is_tripped());

        cb.record_pnl(dec!(-60)); // -110 total > -100 limit
        assert!(cb.is_tripped());
    }

    #[test]
    fn test_circuit_breaker_drawdown() {
        let cb = CircuitBreaker::new(dec!(10000), dec!(5));
        cb.record_pnl(dec!(1000)); // peak = 1000
        assert!(!cb.is_tripped());

        cb.record_pnl(dec!(-60)); // pnl=940, drawdown=6% > 5%
        assert!(cb.is_tripped());
    }

    #[test]
    fn test_circuit_breaker_reset() {
        let cb = CircuitBreaker::new(dec!(100), dec!(10));
        cb.record_pnl(dec!(-200));
        assert!(cb.is_tripped());

        cb.reset();
        assert!(!cb.is_tripped());
    }
}
