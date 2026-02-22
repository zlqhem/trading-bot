use anyhow::Result;
use rust_decimal_macros::dec;
use std::sync::Arc;
use tracing::{info, warn};

use crate::exchange::ExchangeClient;
use crate::execution::position::PositionStore;

pub struct Reconciler {
    client: Arc<dyn ExchangeClient>,
}

impl Reconciler {
    pub fn new(client: Arc<dyn ExchangeClient>) -> Self {
        Self { client }
    }

    pub async fn reconcile(&self, store: &PositionStore) -> Result<ReconcileReport> {
        let mut report = ReconcileReport::default();

        // Get actual positions from exchange
        let futures_account = self.client.get_futures_account().await?;
        let spot_account = self.client.get_spot_account().await?;

        // Check each tracked position against exchange state
        for position in store.active_positions() {
            report.checked += 1;

            // Verify futures position exists
            let futures_match = futures_account
                .positions
                .iter()
                .find(|p| p.symbol == position.symbol && p.position_amt.abs() > dec!(0));

            if futures_match.is_none() {
                warn!(
                    symbol = %position.symbol,
                    position_id = %position.id,
                    "Reconciliation: futures position not found on exchange"
                );
                report.mismatches += 1;
            }

            // Verify spot balance exists
            let base_asset = position.symbol.trim_end_matches("USDT");
            let spot_match = spot_account
                .balances
                .iter()
                .find(|b| b.asset == base_asset && b.free > dec!(0));

            if spot_match.is_none() {
                warn!(
                    symbol = %position.symbol,
                    position_id = %position.id,
                    base_asset = base_asset,
                    "Reconciliation: spot balance not found"
                );
                report.mismatches += 1;
            }
        }

        info!(
            checked = report.checked,
            mismatches = report.mismatches,
            "Reconciliation complete"
        );

        Ok(report)
    }
}

#[derive(Debug, Default)]
pub struct ReconcileReport {
    pub checked: usize,
    pub mismatches: usize,
}
