pub mod basis_arb;
pub mod signals;

use signals::Signal;

use crate::market_data::basis::BasisData;
use crate::market_data::funding::FundingInfo;

pub trait Strategy: Send + Sync {
    fn evaluate(
        &self,
        basis: &BasisData,
        funding: Option<&FundingInfo>,
        has_position: bool,
    ) -> Option<Signal>;

    fn name(&self) -> &str;
}
