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
        let Ok(parts) = self.admit_parts() else {
            return crate::physical_runtime::PhysicalReclaimPass {
                end: refused_reclaim(),
                ..empty_reclaim_pass()
            };
        };
        use crate::physical_runtime::executor::{AdmissibleWork, IoLane, MaintenanceBudget};
        let mut pass = empty_reclaim_pass();
        // No request funds this pass and no caller can cancel it: only the
        // executor's shutdown, observed at every step, ends it early.
        let work = AdmissibleWork::shutdown_bound(IoLane::BackgroundMaintenance);
        let stepped = parts.dispatch_admission.executor().run_maintenance(
            work,
            MaintenanceBudget::unbounded(),
            |scope| self.reclaim_checked(budget, &mut pass, scope),
        );
        // Unfunded steps stop only when the executor refuses them, which
        // refuses the pass; retirement then waits for the next pass.
        if stepped.is_err() {
            pass.end = refused_reclaim();
        }
        pass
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
        let mut pass = empty_reclaim_pass();
        let stepped = self
            .run_maintenance(request, |scope| {
                self.reclaim_checked(budget, &mut pass, scope)
            })
            .map_err(|stop| (pass, stop))?;
        match stepped {
            Ok(Ok(())) => Ok(pass),
            Ok(Err(stop)) => Err((pass, stop)),
            Err(_refusal) => {
                pass.end = refused_reclaim();
                Ok(pass)
            }
        }
    }

    fn reclaim_checked(
        &self,
        budget: crate::physical_runtime::PhysicalReclaimBudget,
        pass: &mut crate::physical_runtime::PhysicalReclaimPass,
        scope: &mut crate::physical_runtime::executor::MaintenanceScope<'_>,
    ) -> Result<(), worth_execution::WorkCeilingDenial> {
        let Ok(parts) = self.admit_parts() else {
            pass.end = refused_reclaim();
            return Ok(());
        };
        let mut admit = || scope.admit();
        admit()?;
        // Reclaim changes only a root on media: publish the WAL-first commits
        // first, as every root-changing publication does. Until they are on
        // media no reclaim root may stack on them: the pass ends unresolved.
        if parts.publication.publish_committed_chain().is_err() {
            pass.end = crate::physical_runtime::PhysicalReclaimPassEnd::Denied(
                crate::physical_runtime::PhysicalRetirementDenial::Unresolved,
            );
            return Ok(());
        }
        use crate::physical_runtime::{
            PhysicalReclaimPassEnd as End, PhysicalRetirementDenial as Denial,
        };
        let (discovered, pending, discovery_failure) = if budget.max_bytes() > 0 {
            parts.publication.charge_superseded_inline_generations(
                usize::try_from(budget.max_artifacts()).unwrap_or(usize::MAX),
                &mut admit,
            )?
        } else {
            (0, false, None)
        };
        pass.discovered_superseded = discovered;
        parts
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
        } else if pending && matches!(pass.end, End::Drained | End::Denied(Denial::Protected)) {
            // Discovery still has a bounded next slice even when none of
            // the already-discovered artifacts can retire under current holds.
            pass.end = End::BudgetExhausted;
        }
        Ok(())
    }

    /// A planning hint; only the allocator's locked batch claim admits work.
    pub(in crate::physical_runtime) fn arena_range_occupancy(&self) -> Option<(usize, usize)> {
        let parts = self.admit_parts().ok()?;
        parts.publication.arena_range_occupancy()
    }

    pub(in crate::physical_runtime) fn completed_displaced_exact(
        &self,
        expected: crate::physical_runtime::durability::DisplacedArtifact,
    ) -> Option<crate::physical_runtime::durability::DisplacedArtifact> {
        let parts = self.admit_parts().ok()?;
        parts.publication.completed_displaced_exact(expected)
    }

    pub(in crate::physical_runtime) fn retire_displaced_artifact(
        &self,
    ) -> Result<
        Option<crate::physical_runtime::durability::DisplacedArtifact>,
        crate::physical_runtime::PhysicalRetirementDenial,
    > {
        let parts = self
            .admit_parts()
            .map_err(|_| crate::physical_runtime::PhysicalRetirementDenial::Waiting)?;
        parts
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

/// The end of a reclaim pass the executor refused, whether before its first
/// step (shutdown began or the scope could not open) or at a later step's
/// admission. Every step it completed stays complete; the remaining
/// retirement waits for the next maintenance pass.
const fn refused_reclaim() -> crate::physical_runtime::PhysicalReclaimPassEnd {
    crate::physical_runtime::PhysicalReclaimPassEnd::Denied(
        crate::physical_runtime::PhysicalRetirementDenial::Waiting,
    )
}
