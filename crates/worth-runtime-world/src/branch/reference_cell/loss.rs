//! A movement the reference refused, with the head it found.
#[cfg(test)]
use super::ProductBranchHeadProtection;
use super::{
    BranchProtectionDenial, ProductBranchReferenceCellDenial, ProductBranchReferenceSnapshot,
};

#[derive(Debug)]
#[cfg(test)]
pub(crate) struct ProductBranchReferencePublishFailure {
    pub(super) denial: ProductBranchReferenceCellDenial,
    pub(super) observed_head: ProductBranchReferenceSnapshot,
    pub(super) successor_protection: ProductBranchHeadProtection,
}

#[derive(Debug)]
pub(crate) struct ProductBranchReferenceLoss {
    pub(super) denial: ProductBranchReferenceCellDenial,
    pub(super) observed_head: ProductBranchReferenceSnapshot,
}

impl ProductBranchReferenceLoss {
    pub(crate) fn cutoff_denial(&self) -> Option<crate::publication::ProductMovementCutoffDenial> {
        match self.denial {
            ProductBranchReferenceCellDenial::Cutoff(denial) => Some(denial),
            _ => None,
        }
    }

    pub(crate) fn cell_denial(&self) -> &ProductBranchReferenceCellDenial {
        &self.denial
    }

    pub(crate) fn protection_denial(&self) -> Option<BranchProtectionDenial> {
        match self.denial {
            ProductBranchReferenceCellDenial::Protection(denial) => Some(denial),
            _ => None,
        }
    }

    pub(crate) fn observed_head(&self) -> &ProductBranchReferenceSnapshot {
        &self.observed_head
    }

    pub(crate) fn is_retired(&self) -> bool {
        matches!(self.denial, ProductBranchReferenceCellDenial::Retired)
    }
}

#[cfg(test)]
impl ProductBranchReferencePublishFailure {
    #[cfg(test)]
    pub(crate) fn denial(&self) -> &ProductBranchReferenceCellDenial {
        &self.denial
    }

    #[cfg(test)]
    pub(crate) fn observed_head(&self) -> &ProductBranchReferenceSnapshot {
        &self.observed_head
    }

    #[cfg(test)]
    pub(crate) fn into_successor_protection(self) -> ProductBranchHeadProtection {
        self.successor_protection
    }
}
