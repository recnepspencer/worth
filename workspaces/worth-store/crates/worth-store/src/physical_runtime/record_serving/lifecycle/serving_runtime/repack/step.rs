//! One repack step, split where a Home journal writer hold begins.
//!
//! Selection scans segment membership for a sparse sealed generation, and
//! coverage may complete a fuzzy Store checkpoint; neither changes a root, so
//! neither needs the writer. Only the repack itself is a WAL-first root step.
//! A sliced caller therefore selects and covers first, without the writer,
//! and holds it only to prepare and execute the selected repack.
//!
//! Executing later, under whatever root commits left, is what preparation
//! already admits: it reuses the selection's scan only under the root the scan
//! was read under, re-reads the generation under any other, and refuses one
//! the retained recovery horizon does not cover. The held step never
//! completes a checkpoint: an uncovered generation refuses the slice instead.
//! `specs/lean/reclaim_writer_hold` proves the split.
use super::super::evacuation::{mutation_key, mutation_request};
use super::super::ServingPhysicalRuntime;
use super::{PhysicalSealedPageRepackPass, PhysicalSealedPageRepackPassEnd as End};
use super::{PhysicalSealedRepackCeiling, SealedGeneration};
use crate::physical_runtime::executor::MaintenanceScope;
use crate::physical_runtime::record_serving::publication::{
    SealedRepackSelection, SealedRepackSource,
};
use crate::physical_runtime::{
    AdmittedRecordPlacementPolicy, PhysicalMutationOutcome, PhysicalMutationPreparationSuccess,
};
use worth_execution::WorkCeilingDenial;
use worth_proof::TransitionOutcome;

/// A sealed generation selected, and covered by the retained recovery
/// horizon, outside any writer hold. Only
/// [`ServingPhysicalRuntime::repack_selected_within_request`] consumes it.
pub struct PhysicalSealedRepackCandidate(SealedRepackSource);

impl std::fmt::Debug for PhysicalSealedRepackCandidate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("PhysicalSealedRepackCandidate")
            .field(&self.0.target())
            .finish()
    }
}

/// What one unheld selection named.
#[derive(Debug)]
pub enum PhysicalSealedRepackSelection {
    /// A covered generation the held step may repack.
    Selected(PhysicalSealedRepackCandidate),
    /// No repack runs this step; the pass ends as it would have.
    Ended(End),
}

impl ServingPhysicalRuntime {
    /// Selects the next sparse sealed generation at or below `ceiling` and
    /// covers it by the retained recovery horizon, completing a maintenance
    /// checkpoint first when it is not yet covered. Funded through `request`;
    /// takes no Home journal writer and changes no root.
    pub fn select_sealed_repack_within_request(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        ceiling: Option<PhysicalSealedRepackCeiling>,
    ) -> Result<PhysicalSealedRepackSelection, WorkCeilingDenial> {
        let ceiling = ceiling.map(|limit| limit.0);
        let selected =
            self.run_maintenance(request, |scope| self.select_covered(ceiling, scope))?;
        Ok(match selected {
            Ok(Ok(RepackSelection::Covered(source))) => {
                PhysicalSealedRepackSelection::Selected(PhysicalSealedRepackCandidate(source))
            }
            Ok(Ok(RepackSelection::Ended(end))) => PhysicalSealedRepackSelection::Ended(end),
            Ok(Err(stop)) => return Err(stop),
            Err(_refusal) => PhysicalSealedRepackSelection::Ended(End::Refused),
        })
    }

    /// Prepares and executes the repack of `candidate`, funded through
    /// `request`: one generation, or none when preparation refuses. A sliced
    /// caller runs it under the Home journal writer; it completes no
    /// checkpoint and selects nothing.
    pub fn repack_selected_within_request(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        placement: AdmittedRecordPlacementPolicy,
        candidate: PhysicalSealedRepackCandidate,
    ) -> Result<PhysicalSealedPageRepackPass, (PhysicalSealedPageRepackPass, WorkCeilingDenial)>
    {
        let mut pass = PhysicalSealedPageRepackPass {
            repacked_generations: 0,
            end: End::Refused,
        };
        let stepped = self
            .run_maintenance(request, |scope| {
                scope.admit()?;
                if self.repack_selected(placement, candidate.0) {
                    pass.repacked_generations = 1;
                    pass.end = End::BudgetExhausted;
                }
                Ok(())
            })
            .map_err(|stop| (pass, stop))?;
        match stepped {
            Ok(Ok(())) | Err(_) => Ok(pass),
            Ok(Err(stop)) => Err((pass, stop)),
        }
    }

    /// One step's selection: the next candidate at or below `ceiling`,
    /// covered by the retained recovery horizon, or how the pass ends.
    pub(super) fn select_covered(
        &self,
        ceiling: Option<SealedGeneration>,
        scope: &mut MaintenanceScope<'_>,
    ) -> Result<RepackSelection, WorkCeilingDenial> {
        let Ok(parts) = self.admit_parts() else {
            return Ok(RepackSelection::Ended(End::Refused));
        };
        scope.admit()?;
        let candidate = match parts.publication.next_sealed_page_repack(ceiling) {
            Ok(SealedRepackSelection::Candidate(candidate)) => candidate,
            Ok(SealedRepackSelection::ScanExhausted) => {
                return Ok(RepackSelection::Ended(End::BudgetExhausted));
            }
            Ok(SealedRepackSelection::Idle) => return Ok(RepackSelection::Ended(End::Idle)),
            Err(_) => return Ok(RepackSelection::Ended(End::Refused)),
        };
        scope.admit()?;
        Ok(if self.cover_by_recovery_horizon(&candidate, scope) {
            RepackSelection::Covered(candidate)
        } else {
            RepackSelection::Ended(End::Refused)
        })
    }

    /// One step's repack of a selected candidate: whether it completed.
    pub(super) fn repack_selected(
        &self,
        placement: AdmittedRecordPlacementPolicy,
        candidate: SealedRepackSource,
    ) -> bool {
        let Ok(parts) = self.admit_parts() else {
            return false;
        };
        let submission = self.record_submission();
        let Some(request) = mutation_key(&submission).and_then(|key| mutation_request(&key)) else {
            return false;
        };
        match parts
            .publication
            .prepare_sealed_page_repack(placement, request, candidate)
            .into_raw()
        {
            TransitionOutcome::Success(PhysicalMutationPreparationSuccess::Prepared(prepared)) => {
                matches!(prepared.execute(), PhysicalMutationOutcome::Completed(_))
            }
            _ => false,
        }
    }
}

/// What one step's selection named.
pub(super) enum RepackSelection {
    Covered(SealedRepackSource),
    Ended(End),
}
