//! A typed address determines the whole range, even before the first insert.
use crate::Error;
use worth_query_decl::lowering::ReductionDecl;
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
impl crate::home::Core {
    pub(crate) fn reduction_slot<R: WorthReduction>(
        &self,
    ) -> Result<(usize, worth_id::SchemaAspectId), Error> {
        let name = R::NAME;
        if let Some((aspect, logical, slot)) = self.lowered.index(name)?.reduction()
            && self.program.parts().reductions.get(logical) == Some(&ReductionDecl::of::<R>())
        {
            return Ok((slot, aspect));
        }
        Err(Error::unsupported(name, "foreign reduction"))
    }
}
