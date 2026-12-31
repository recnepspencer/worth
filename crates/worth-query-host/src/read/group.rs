//! A typed address determines the whole range, even before the first insert.
use super::PinnedSnapshot;
use crate::{schema::IndexPlan, Error};
use worth_query_decl::{
    lowering::ReductionDecl, Declares, GroupKey, GroupRef, Reduced, Reduction, WorthReduction,
};

impl<P> PinnedSnapshot<P> {
    /// Fold a declared group in its total order. Missing field or owner
    /// rights withhold even the distinction between empty and occupied.
    pub fn reduced<R: WorthReduction>(
        &self,
        at: &GroupRef<R::Group>,
    ) -> Result<Reduced<R::Summary>, Error>
    where
        P: Declares<Reduction, R>,
    {
        self.inner.reduced::<R>(at)
    }
}
impl super::PinnedCore {
    pub(super) fn reduced<R: WorthReduction>(
        &self,
        at: &GroupRef<R::Group>,
    ) -> Result<Reduced<R::Summary>, Error> {
        let pin = self.pinned()?;
        let (slot, _) = pin.core.reduction_slot::<R>()?;
        pin.reduced(slot, at.owner().id(), &at.key().values()?)
    }
}
impl crate::home::Core {
    pub(crate) fn reduction_slot<R: WorthReduction>(
        &self,
    ) -> Result<(usize, worth_id::SchemaAspectId), Error> {
        let name = R::NAME;
        if let IndexPlan::Reduction {
            aspect,
            logical,
            slot,
            ..
        } = self.lowered.index(name)?.plan
            && self.program.parts().reductions.get(logical) == Some(&ReductionDecl::of::<R>())
        {
            return Ok((slot, aspect));
        }
        Err(Error::unsupported(name, "foreign reduction"))
    }
}
