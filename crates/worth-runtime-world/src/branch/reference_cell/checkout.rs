//! One live checkout of a World-owned product branch reference.
use super::ProductBranchReferenceCell;
use crate::identity::ProductBranchIncarnation;
use worth_execution::report::Disposition::{Final, Retry};
use worth_execution::report::RetryHint::WithFreshAuthority;
use worth_execution::WorkCeilingDenial;

#[derive(Debug)]
pub enum ProductBranchCheckoutDenial {
    Unavailable,
    Capacity,
    Request(WorkCeilingDenial),
}

crate::denial_report::world_denial_report!(ProductBranchCheckoutDenial, "branch_checkout", {
    Self::Unavailable => ("unavailable", "The World branch is unavailable for checkout.", (Unavailable, Retry(WithFreshAuthority))),
    Self::Capacity => ("capacity", "The World branch checkout count is exhausted.", (Exhausted, Final)),
    Self::Request(cause) => ("request", "Execution stopped World branch checkout.", (from cause)),
});

/// Keeps this exact occurrence checked out until released. It grants no
/// publication or domain authorization.
#[derive(Debug)]
pub struct ProductBranchCheckout {
    occurrence: ProductBranchIncarnation,
    cell: ProductBranchReferenceCell,
}

impl ProductBranchCheckout {
    pub const fn occurrence(&self) -> ProductBranchIncarnation {
        self.occurrence
    }
}

impl Drop for ProductBranchCheckout {
    fn drop(&mut self) {
        let mut image = self.cell.state.write();
        image.checkouts -= 1;
    }
}

impl ProductBranchReferenceCell {
    pub(crate) fn check_out(&self) -> Result<ProductBranchCheckout, ProductBranchCheckoutDenial> {
        let mut image = self.state.write();
        if image.protection.is_none() || image.movement.denial().is_some() {
            return Err(ProductBranchCheckoutDenial::Unavailable);
        }
        image.checkouts = image
            .checkouts
            .checked_add(1)
            .ok_or(ProductBranchCheckoutDenial::Capacity)?;
        Ok(ProductBranchCheckout {
            occurrence: image.snapshot.lifecycle(),
            cell: self.clone(),
        })
    }
}
