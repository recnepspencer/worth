//! The desk's only publication of a reviewed supplier price.
use worth_query_host::{Approval, ConflictReview, Receipt, Session};

use crate::{Error, PurchaseDesk, Workshop, PRICE_INTAKES};

impl PurchaseDesk {
    /// Land the reviewed price on `MAIN` and retire its intake atomically.
    pub fn land(
        &self,
        lander: &Session<Workshop>,
        review: ConflictReview<Workshop>,
        approval: Option<&Approval>,
    ) -> Result<Receipt, Error> {
        Ok(self
            .ingress()
            .intakes()
            .land(PRICE_INTAKES, lander, review, approval)?)
    }
}
