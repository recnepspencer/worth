//! Preparation belongs to the admitted attempt, never to the plan.
use super::Session;
use crate::write::{Plan, Preparation, PreparedAction, Proposal};
use crate::{Error, Shown};
use worth_query_decl::lowering::{Action, Declares, ProgramScope};

impl<P: ProgramScope> Session<P> {
    /// Prepare once on the admitted snapshot, with no transaction open. A
    /// matching receipt replays without calling `prepare`. A new write must
    /// still land on the shown head, even for a latest action.
    ///
    /// Put every caller choice in the plan. The prepared value (for example,
    /// a fresh upload ticket) does not enter the request digest. Preparation
    /// can run again after a refusal, so its external work must tolerate retries.
    pub fn execute_prepared<A: PreparedAction<P>, E>(
        &self,
        plan: &Plan<A>,
        prepare: impl FnOnce(&Shown<P>) -> Result<A::Prepared, E>,
    ) -> Result<A::Made, E>
    where
        P: Declares<Action, A>,
        E: From<A::Refusal> + From<Error>,
    {
        self.commit_plan(plan, None, Some(Preparation::new(prepare)), |_| Ok(()))
    }

    /// Prepare and settle once without publishing. A replay answers without
    /// preparation. A fresh proposal holds its key until dropped or published,
    /// and publication requires the exact head shown to `prepare`.
    pub fn with_prepared<A: PreparedAction<P>, E>(
        &self,
        plan: &Plan<A>,
        prepare: impl FnOnce(&Shown<P>) -> Result<A::Prepared, E>,
    ) -> Result<Proposal<P, A::Made, ()>, E>
    where
        P: Declares<Action, A>,
        E: From<A::Refusal> + From<Error>,
    {
        self.stage_plan(plan, None, Some(Preparation::new(prepare)))
    }
}
