//! The commit through which an external answerer supplies an asked value.
//! No program declares it: only the holder of the answer's permit runs it,
//! and it acts on the answer row alone.
use worth_query_decl::lowering::{WorthAction, WorthAnswer, Writes};
use worth_query_decl::{lowering::JobAnswered, EntityRef};

use super::Session;
use crate::{Draft, Error};

impl<P: worth_query_decl::WorthProgram> Session<P> {
    /// Runs `write` as platform action `S` on `row`, on the latest head.
    #[doc(hidden)]
    pub(crate) fn try_supply_inner<A, S, R, E>(
        &self,
        grant: &worth_query_runtime::PlatformRecordGrant<P>,
        row: EntityRef<A>,
        mut write: impl FnMut(&mut Draft<'_, P, S>) -> Result<R, E>,
    ) -> Result<(R, worth_home::Receipt), E>
    where
        A: WorthAnswer<Supplier = JobAnswered>,
        S: WorthAction + Writes<A>,
        E: From<Error>,
    {
        grant.require::<worth_query_decl::lowering::JobRun>(&self.inner.core)?;
        let action_decl = S::ACTION;
        if self
            .inner
            .core
            .program
            .parts()
            .actions
            .iter()
            .any(|declared| declared.name() == action_decl.name())
        {
            return Err(Error::unsupported(
                action_decl.name(),
                "platform supply action cannot shadow a declared program action",
            )
            .into());
        }
        let written = action_decl.written();
        let valid_targets = !written.is_empty()
            && written.iter().all(|target| match target {
                worth_query_decl::lowering::ActionWrite::Row(name) => {
                    *name == A::ROW_NAME
                        || self
                            .inner
                            .core
                            .program
                            .entity(name)
                            .is_some_and(|e| e.part_of() == Some(A::ROW_NAME))
                }
                worth_query_decl::lowering::ActionWrite::Field(_) => false,
            });
        if !valid_targets {
            return Err(Error::unsupported(
                action_decl.name(),
                "platform supply action may write only its answer row and family parts",
            )
            .into());
        }
        let resources = self.resources_ref()?;
        let target = (self.current_branch()?, self.inner.actor);
        let claim = (row.id(), None, None);
        crate::write::act(
            &self.inner.core,
            resources,
            target,
            claim,
            None,
            worth_query_runtime::plan_intent(
                self.program().name(),
                S::ACTION,
                row.id(),
                &[],
                None,
                None,
            ),
            None,
            None,
            &mut write,
            None,
        )
        .and_then(|(r, delivery): (R, Option<crate::Delivery>)| {
            let Some(crate::Delivery::Published(receipt)) = delivery else {
                return Err(Error::release_unavailable().into());
            };
            Ok((r, receipt))
        })
    }
}
