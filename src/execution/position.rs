use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct Position {
    pub id: Uuid,
    pub symbol: String,
    pub quantity: Decimal,
    pub spot_entry_price: Decimal,
    pub futures_entry_price: Decimal,
    pub entry_basis_pct: Decimal,
    pub spot_order_id: u64,
    pub futures_order_id: u64,
    pub opened_at: DateTime<Utc>,
    pub status: PositionStatus,
    pub realized_pnl: Option<Decimal>,
    pub closed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PositionStatus {
    Open,
    Closing,
    Closed,
}

impl Position {
    pub fn notional_value(&self) -> Decimal {
        self.quantity * self.spot_entry_price
    }

    pub fn unrealized_pnl(&self, current_spot: Decimal, current_futures: Decimal) -> Decimal {
        // Long spot: profit when spot goes up
        let spot_pnl = (current_spot - self.spot_entry_price) * self.quantity;
        // Short futures: profit when futures goes down
        let futures_pnl = (self.futures_entry_price - current_futures) * self.quantity;
        spot_pnl + futures_pnl
    }
}

#[derive(Debug)]
pub struct PositionStore {
    positions: HashMap<Uuid, Position>,
}

impl PositionStore {
    pub fn new() -> Self {
        Self {
            positions: HashMap::new(),
        }
    }

    pub fn open(&mut self, position: Position) -> Uuid {
        let id = position.id;
        self.positions.insert(id, position);
        id
    }

    pub fn close(
        &mut self,
        id: &Uuid,
        realized_pnl: Decimal,
    ) -> Option<&Position> {
        if let Some(pos) = self.positions.get_mut(id) {
            pos.status = PositionStatus::Closed;
            pos.realized_pnl = Some(realized_pnl);
            pos.closed_at = Some(Utc::now());
            return Some(pos);
        }
        None
    }

    pub fn get(&self, id: &Uuid) -> Option<&Position> {
        self.positions.get(id)
    }

    pub fn get_by_symbol(&self, symbol: &str) -> Option<&Position> {
        self.positions
            .values()
            .find(|p| p.symbol == symbol && p.status == PositionStatus::Open)
    }

    pub fn has_open_position(&self, symbol: &str) -> bool {
        self.get_by_symbol(symbol).is_some()
    }

    pub fn active_count(&self) -> usize {
        self.positions
            .values()
            .filter(|p| p.status == PositionStatus::Open)
            .count()
    }

    pub fn total_exposure(&self) -> Decimal {
        self.positions
            .values()
            .filter(|p| p.status == PositionStatus::Open)
            .map(|p| p.notional_value())
            .sum()
    }

    pub fn active_positions(&self) -> Vec<&Position> {
        self.positions
            .values()
            .filter(|p| p.status == PositionStatus::Open)
            .collect()
    }

    pub fn all_positions(&self) -> Vec<&Position> {
        self.positions.values().collect()
    }
}

impl Default for PositionStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    fn make_position(symbol: &str, qty: Decimal, spot: Decimal, futures: Decimal) -> Position {
        Position {
            id: Uuid::new_v4(),
            symbol: symbol.to_string(),
            quantity: qty,
            spot_entry_price: spot,
            futures_entry_price: futures,
            entry_basis_pct: dec!(0.5),
            spot_order_id: 1,
            futures_order_id: 2,
            opened_at: Utc::now(),
            status: PositionStatus::Open,
            realized_pnl: None,
            closed_at: None,
        }
    }

    #[test]
    fn test_position_pnl() {
        let pos = make_position("BTCUSDT", dec!(0.1), dec!(50000), dec!(50250));
        // If spot goes to 50100 and futures to 50100 (converge)
        let pnl = pos.unrealized_pnl(dec!(50100), dec!(50100));
        // Spot PnL: (50100-50000)*0.1 = 10
        // Futures PnL: (50250-50100)*0.1 = 15
        // Total = 25
        assert_eq!(pnl, dec!(25));
    }

    #[test]
    fn test_position_store() {
        let mut store = PositionStore::new();
        let pos = make_position("BTCUSDT", dec!(0.1), dec!(50000), dec!(50250));
        let id = pos.id;
        store.open(pos);

        assert_eq!(store.active_count(), 1);
        assert!(store.has_open_position("BTCUSDT"));
        assert_eq!(store.total_exposure(), dec!(5000));

        store.close(&id, dec!(25));
        assert_eq!(store.active_count(), 0);
    }
}
