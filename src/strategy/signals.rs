use rust_decimal::Decimal;

#[derive(Debug, Clone)]
pub enum SignalAction {
    Enter,
    Exit,
    StopLoss,
}

#[derive(Debug, Clone)]
pub struct Signal {
    pub symbol: String,
    pub action: SignalAction,
    pub basis_pct: Decimal,
    pub reason: String,
}

impl std::fmt::Display for Signal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "[{}] {:?} {} (basis: {}%)",
            self.symbol, self.action, self.reason, self.basis_pct
        )
    }
}
