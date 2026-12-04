use super::ServingPhysicalRuntime;

impl ServingPhysicalRuntime {
    /// Retires one segment or extent generation displaced by a published rewrite.
    /// A live reader blocks retirement until its protected root is released.
    pub fn retire_displaced_segment(
        &self,
    ) -> Result<(), crate::physical_runtime::PhysicalRetirementDenial> {
        self.retire_displaced_artifact().map(|_| ())
    }

    /// One bounded incremental reclamation pass (`ReclaimBudget`). Each
    /// artifact is admitted against the remaining budget atomically with its
    /// claim and retired through the same verified planner as
    /// [`Self::retire_displaced_segment`], so a pass never retires more than
    /// the budget slice and skips protected artifacts instead of wedging on
    /// them.
    pub fn reclaim_within_budget(
        &self,
        budget: crate::physical_runtime::PhysicalReclaimBudget,
    ) -> crate::physical_runtime::PhysicalReclaimPass {
        let mut pass = empty_reclaim_pass();
        match self.reclaim_checked(budget, &mut pass, || Ok::<_, std::convert::Infallible>(())) {
            Ok(()) => pass,
            Err(stop) => match stop {},
        }
    }

    /// Fund every retirement step through the caller's execution. An
    /// interruption reports progress already made by this pass.
    pub fn reclaim_within_request(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        budget: crate::physical_runtime::PhysicalReclaimBudget,
    ) -> Result<
        crate::physical_runtime::PhysicalReclaimPass,
        (
            crate::physical_runtime::PhysicalReclaimPass,
            worth_execution::WorkCeilingDenial,
        ),
    > {
        use worth_execution::WorkCeilingDenial;
        let mut pass = empty_reclaim_pass();
        let stepped = request
            .run_native_with_checkpoint(|context| {
                self.reclaim_checked(budget, &mut pass, || {
                    if context.has_accounting() {
                        context.checkpoint(1)
                    } else {
                        context.poll()
                    }
                    .map_err(WorkCeilingDenial::Stopped)
                })
            })
            .map_err(|stop| (pass, stop))?;
        stepped.0.map_err(|stop| (pass, stop))?;
        Ok(pass)
    }

    fn reclaim_checked<Stop>(
        &self,
        budget: crate::physical_runtime::PhysicalReclaimBudget,
        pass: &mut crate::physical_runtime::PhysicalReclaimPass,
        mut admit: impl FnMut() -> Result<(), Stop>,
    ) -> Result<(), Stop> {
        admit()?;
        // Reclaim changes only a root on media: publish the WAL-first commits
        // first, as every root-changing publication does. Until they are on
        // media no reclaim root may stack on them: the pass ends unresolved.
        if self.parts.publication.publish_committed_chain().is_err() {
            pass.end = crate::physical_runtime::PhysicalReclaimPassEnd::Denied(
                crate::physical_runtime::PhysicalRetirementDenial::Unresolved,
            );
            return Ok(());
        }
        use crate::physical_runtime::{
            PhysicalReclaimPassEnd as End, PhysicalRetirementDenial as Denial,
        };
        let (discovered, pending, discovery_failure) = if budget.max_bytes() > 0 {
            self.parts
                .publication
                .charge_superseded_inline_generations(
                    usize::try_from(budget.max_artifacts()).unwrap_or(usize::MAX),
                    &mut admit,
                )?
        } else {
            (0, false, None)
        };
        pass.discovered_superseded = discovered;
        self.parts
            .publication
            .reclaim_pass_checked(&self.checkpoints(), budget, pass, admit)?;
        if let Some(denial) = discovery_failure {
            if matches!(
                pass.end,
                End::Drained
                    | End::BudgetExhausted
                    | End::Denied(
                        Denial::Absent
                            | Denial::Protected
                            | Denial::Waiting
                            | Denial::ArenaIndexCapacity
                    )
            ) {
                pass.end = End::Denied(denial);
            }
        } else if pending && pass.end == End::Drained {
            pass.end = End::BudgetExhausted;
        }
        Ok(())
    }

    /// A planning hint; only the allocator's locked batch claim admits work.
    pub(in crate::physical_runtime) fn arena_range_occupancy(&self) -> Option<(usize, usize)> {
        self.parts.publication.arena_range_occupancy()
    }

    pub(in crate::physical_runtime) fn completed_displaced_exact(
        &self,
        expected: crate::physical_runtime::durability::DisplacedArtifact,
    ) -> Option<crate::physical_runtime::durability::DisplacedArtifact> {
        self.parts.publication.completed_displaced_exact(expected)
    }

    pub(in crate::physical_runtime) fn retire_displaced_artifact(
        &self,
    ) -> Result<
        Option<crate::physical_runtime::durability::DisplacedArtifact>,
        crate::physical_runtime::PhysicalRetirementDenial,
    > {
        self.parts
            .publication
            .retire_displaced_artifact(&self.checkpoints())
    }
}

fn empty_reclaim_pass() -> crate::physical_runtime::PhysicalReclaimPass {
    crate::physical_runtime::PhysicalReclaimPass {
        retired_artifacts: 0,
        retired_bytes: 0,
        discovered_superseded: 0,
        end: crate::physical_runtime::PhysicalReclaimPassEnd::Drained,
    }
}
