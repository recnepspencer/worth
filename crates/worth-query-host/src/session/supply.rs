//! The commit through which an external answerer supplies an asked value.
//! No program declares it: only the holder of the answer's permit runs it,
//! and it acts on the answer row alone.
use worth_query_decl::lowering::{WorthAction, WorthAnswer, Writes};
use worth_query_decl::{lowering::JobAnswered, EntityRef};

use super::Session;
use crate::{write::Repeat, Acted, Draft, Error};

impl<P: worth_query_decl::WorthProgram> Session<P> {
    /// Runs `write` as platform action `S` on `row`, on the latest head.
    #[doc(hidden)]
    pub(crate) fn try_supply_inner<A, S, R, E>(
        &self,
        grant: &worth_query_runtime::PlatformRecordGrant<P>,
        row: EntityRef<A>,
        mut write: impl FnMut(&mut Draft<'_, P, S>) -> Result<R, E>,
    ) -> Result<Acted<R>, E>
    where
        A: WorthAnswer<Supplier = JobAnswered>,
        S: WorthAction + Writes<A>,
        E: From<Error>,
    {
        grant.require::<worth_query_decl::lowering::JobRun>(&self.inner.core)?;
        let target = (self.branch()?, self.inner.actor);
        let claim = (row.id(), None, None);
        crate::write::act(
            &self.inner.core,
            target,
            claim,
            None,
            Repeat::Fresh,
            &mut write,
            None,
        )
    }
}
