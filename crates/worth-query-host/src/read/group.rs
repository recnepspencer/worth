//! A typed address determines the whole range, even before the first insert.
use crate::Error;
use worth_query_decl::lowering::{GroupKey, GroupRef, Reduced, WorthReduction};

impl super::PinnedCore {
    pub(super) fn reduction<R: WorthReduction>(
        &self,
        at: &GroupRef<R::Group>,
    ) -> Result<Reduced<R::Summary>, Error> {
        let pin = self.pinned()?;
        let (slot, _) = pin.core.reduction_slot::<R>()?;
        pin.reduction(slot, at.owner().id(), &at.key().values()?)
    }
}
