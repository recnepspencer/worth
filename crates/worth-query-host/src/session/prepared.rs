//! Preparation belongs to the admitted attempt, never to the plan.
use std::cell::OnceCell;

use super::Session;
use crate::home::Fenced;
use crate::write::{self, ActionRun, Codec, Draft, Plan, PreparedAction};
use crate::{Error, Shown};
use worth_query_decl::lowering::{Action, Declares, ProgramScope};
use worth_relational::{BranchHead, ReadView};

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
        let decl = A::ACTION;
        if decl.approval_rule().is_some() || decl.fresh_auth_policy().is_some() {
            return Err(Error::unsupported(
                decl.name(),
                "quorum and fresh_auth cannot authorize prepared values",
            )
            .into());
        }
        let core = &self.inner.core;
        let branch = self.current_branch()?;
        let reader = self.reader();
        let resources = self.resources_ref()?;
        let request = plan.resolve(self.program().name(), branch, reader, None)?;
        let action = ActionRun::admit(
            core,
            (branch, reader),
            (decl, request.subject, plan.intent()),
            None,
            None,
            request.repeat,
        )?;
        let prepared = OnceCell::new();
        let work = |head: BranchHead, view: ReadView| -> Result<(), E> {
            action.check_preparation(&view)?;
            request.check_preparation_head(head)?;
            let posture = view.posture().map_err(Error::from)?.into();
            let shown = Shown::from_view(core, reader, head, Fenced { posture, view }, core.now()?);
            let value = prepare(&shown)?;
            prepared
                .set((*shown.head(), value))
                .map_err(|_| Error::release_unavailable())?;
            Ok(())
        };
        let mut apply = |draft: &mut Draft<'_, P, A>| {
            let (head, value) = prepared.get().ok_or_else(Error::release_unavailable)?;
            request.apply(draft, Some((&action, head)), |draft, input| {
                A::apply_prepared(draft, input, value, resources).map_err(E::from)
            })
        };
        let result = if let Some(retry) = request.repeat {
            write::run_keyed(
                core,
                resources,
                (branch, reader),
                (retry.key, retry.request, request.reviewed),
                &action,
                Codec::identity(),
                &mut apply,
                Some(Box::new(work)),
                None,
            )?
        } else {
            let view = core.open_view(branch, reader, None)?.view;
            let (head, _) = view.branch_head().map_err(Error::from)?;
            work(head, view)?;
            write::attempt(core, (branch, reader), &action, resources, &mut apply)?
        };
        Ok(self.released(result))
    }
}
