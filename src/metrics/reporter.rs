use tracing::info;

use crate::execution::position::PositionStore;
use crate::market_data::basis::BasisTracker;
use crate::market_data::order_book::OrderBookTracker;

use super::pnl::PnlTracker;

pub struct MetricsReporter;

impl MetricsReporter {
    pub fn report(
        pnl_tracker: &PnlTracker,
        position_store: &PositionStore,
        book: &OrderBookTracker,
        basis_tracker: &BasisTracker,
    ) {
        let snapshot = pnl_tracker.snapshot(position_store, book);

        info!(
            total_pnl = %snapshot.total_pnl,
            realized = %snapshot.total_realized,
            unrealized = %snapshot.total_unrealized,
            trades = snapshot.trade_count,
            wins = snapshot.win_count,
            losses = snapshot.loss_count,
            active_positions = position_store.active_count(),
            total_exposure = %position_store.total_exposure(),
            "=== METRICS REPORT ==="
        );

        // Report basis for each symbol
        for (symbol, basis) in basis_tracker.all() {
            info!(
                symbol = %symbol,
                basis_pct = %basis.basis_pct,
                spot = %basis.spot_mid,
                futures = %basis.futures_mid,
                "Basis status"
            );
        }

        // Report per-symbol PnL
        for (symbol, spnl) in &snapshot.per_symbol {
            info!(
                symbol = %symbol,
                realized = %spnl.realized,
                unrealized = %spnl.unrealized,
                "Symbol PnL"
            );
        }

        // Win rate
        if snapshot.trade_count > 0 {
            let win_rate =
                (snapshot.win_count as f64 / snapshot.trade_count as f64) * 100.0;
            info!(win_rate = %format!("{:.1}%", win_rate), "Win rate");
        }
    }
}
