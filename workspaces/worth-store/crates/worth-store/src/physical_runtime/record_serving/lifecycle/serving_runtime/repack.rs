//! Bounded sealed-page repacking, scheduled by Home maintenance.
//!
//! Each step selects one sparse sealed segment generation and runs one
//! repack: the generation's live records move to fresh tail pages and its
//! pages leave segment membership in the same root step. Vacating a page
//! whose WAL image recovery could still replay would make it a redo target
//! no root routes, so a step first requires that the retained recovery
//! horizon (the WAL end of the newest checkpoint this runtime's maintenance
//! completed) covers every page of the generation, and completes a fuzzy
//! Store checkpoint only when it does not. One checkpoint covers every
//! generation that existed when it was admitted, so a pass checkpoints at
//! most once before its steps. The file is then a displaced artifact the
//! reclaim pass deletes once a completed checkpoint captured a root past the
//! repack's source root and no live root, pin, lease or reader reaches the
//! roots that named it, so a pass that vacated anything completes one
//! checkpoint after its steps; that one also covers the next pass's
//! candidates. Every step is funded through the caller's request; foreground
//! commits never run it.
use super::evacuation::{mutation_key, mutation_request};
use super::ServingPhysicalRuntime;
use crate::physical_runtime::executor::MaintenanceScope;
use crate::physical_runtime::record_serving::publication::SealedRepackSource;
use crate::physical_runtime::{
    AdmittedRecordPlacementPolicy, PhysicalMutationOutcome, PhysicalMutationPreparationSuccess,
    SealedGeneration,
};
use worth_execution::WorkCeilingDenial;
use worth_proof::TransitionOutcome;

/// Tail generation ceiling captured at the start of one repack round so sliced
/// passes skip fresh sparse generations created by the same round.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalSealedRepackCeiling(SealedGeneration);

/// How one repack pass ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalSealedPageRepackPassEnd {
    /// No sealed generation is sparse enough to repack.
    Idle,
    /// The selection or repack budget was spent. A later pass resumes.
    BudgetExhausted,
    /// Selection, the checkpoint basis or a repack refused; a later pass
    /// starts over.
    Refused,
}

/// Sealed generations one pass vacated and how it ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalSealedPageRepackPass {
    pub repacked_generations: u64,
    pub end: PhysicalSealedPageRepackPassEnd,
}

impl ServingPhysicalRuntime {
    /// Captures the current inline tail generation as a round ceiling for
    /// [`Self::repack_sealed_pages_within_request_below`].
    pub fn sealed_repack_ceiling(&self) -> Option<PhysicalSealedRepackCeiling> {
        self.parts
            .publication
            .current_tail_generation()
            .map(PhysicalSealedRepackCeiling)
    }

    /// Repacks at most `max_generations` sparse sealed generations, each step
    /// funded through `request`, then completes one maintenance checkpoint
    /// when any generation was vacated so reclaim can retire its file. An
    /// interruption reports progress so far.
    pub fn repack_sealed_pages_within_request(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        placement: AdmittedRecordPlacementPolicy,
        max_generations: u64,
    ) -> Result<
        PhysicalSealedPageRepackPass,
        (
            PhysicalSealedPageRepackPass,
            worth_execution::WorkCeilingDenial,
        ),
    > {
        self.repack_within_request(
            request,
            placement,
            max_generations,
            self.sealed_repack_ceiling(),
            true,
        )
    }

    /// Repacks at most `max_generations` sparse sealed generations older than
    /// or equal to `ceiling`, preserving one round's ceiling across sliced
    /// writer holds so a round never chases fresh sparse outputs it created.
    ///
    /// Sliced callers defer the trailing retirement checkpoint across their
    /// slices and call [`Self::complete_sealed_repack_checkpoint_within_request`]
    /// once after the round's repack phase vacated any generation.
    pub fn repack_sealed_pages_within_request_below(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        placement: AdmittedRecordPlacementPolicy,
        max_generations: u64,
        ceiling: Option<PhysicalSealedRepackCeiling>,
    ) -> Result<
        PhysicalSealedPageRepackPass,
        (
            PhysicalSealedPageRepackPass,
            worth_execution::WorkCeilingDenial,
        ),
    > {
        self.repack_within_request(request, placement, max_generations, ceiling, false)
    }

    /// Completes one trailing maintenance checkpoint after a sliced repack
    /// round vacated generations so reclaim can retire their vacated files
    /// and the next round starts with a covering recovery horizon.
    pub fn complete_sealed_repack_checkpoint_within_request(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<bool, worth_execution::WorkCeilingDenial> {
        let checkpointed = self.run_maintenance(request, |scope| {
            scope.admit()?;
            Ok(self.maintenance_checkpoint(scope).is_some())
        })?;
        checkpointed.unwrap_or(Ok(false))
    }

    fn repack_within_request(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        placement: AdmittedRecordPlacementPolicy,
        max_generations: u64,
        ceiling: Option<PhysicalSealedRepackCeiling>,
        trailing_checkpoint: bool,
    ) -> Result<
        PhysicalSealedPageRepackPass,
        (
            PhysicalSealedPageRepackPass,
            worth_execution::WorkCeilingDenial,
        ),
    > {
        let mut pass = PhysicalSealedPageRepackPass {
            repacked_generations: 0,
            end: PhysicalSealedPageRepackPassEnd::Idle,
        };
        let ceiling = ceiling.map(|limit| limit.0);
        let stepped = self
            .run_maintenance(request, |scope| {
                self.repack_steps(placement, max_generations, ceiling, &mut pass, scope)?;
                if trailing_checkpoint && pass.repacked_generations > 0 {
                    scope.admit()?;
                    if self.maintenance_checkpoint(scope).is_none() {
                        pass.end = PhysicalSealedPageRepackPassEnd::Refused;
                    }
                }
                Ok(())
            })
            .map_err(|stop| (pass, stop))?;
        match stepped {
            Ok(Ok(())) => Ok(pass),
            Ok(Err(stop)) => Err((pass, stop)),
            Err(_refusal) => {
                pass.end = PhysicalSealedPageRepackPassEnd::Refused;
                Ok(pass)
            }
        }
    }

    fn repack_steps(
        &self,
        placement: AdmittedRecordPlacementPolicy,
        max_generations: u64,
        ceiling: Option<SealedGeneration>,
        pass: &mut PhysicalSealedPageRepackPass,
        scope: &mut MaintenanceScope<'_>,
    ) -> Result<(), WorkCeilingDenial> {
        use crate::physical_runtime::record_serving::publication::SealedRepackSelection;
        let director = &self.parts.publication;
        let submission = self.record_submission();
        loop {
            if pass.repacked_generations >= max_generations {
                pass.end = PhysicalSealedPageRepackPassEnd::BudgetExhausted;
                return Ok(());
            }
            scope.admit()?;
            let candidate = match director.next_sealed_page_repack(ceiling) {
                Ok(SealedRepackSelection::Candidate(candidate)) => candidate,
                Ok(SealedRepackSelection::ScanExhausted) => {
                    pass.end = PhysicalSealedPageRepackPassEnd::BudgetExhausted;
                    return Ok(());
                }
                Ok(SealedRepackSelection::Idle) => {
                    pass.end = PhysicalSealedPageRepackPassEnd::Idle;
                    return Ok(());
                }
                Err(_) => {
                    pass.end = PhysicalSealedPageRepackPassEnd::Refused;
                    return Ok(());
                }
            };
            scope.admit()?;
            let request = self
                .cover_by_recovery_horizon(&candidate, scope)
                .then(|| mutation_key(&submission))
                .flatten()
                .and_then(|key| mutation_request(&key));
            let Some(request) = request else {
                pass.end = PhysicalSealedPageRepackPassEnd::Refused;
                return Ok(());
            };
            let repacked = match director
                .prepare_sealed_page_repack(placement, request, candidate)
                .into_raw()
            {
                TransitionOutcome::Success(PhysicalMutationPreparationSuccess::Prepared(
                    prepared,
                )) => matches!(prepared.execute(), PhysicalMutationOutcome::Completed(_)),
                _ => false,
            };
            if !repacked {
                pass.end = PhysicalSealedPageRepackPassEnd::Refused;
                return Ok(());
            }
            pass.repacked_generations += 1;
        }
    }

    /// Whether the retained recovery horizon covers `candidate`, completing a
    /// maintenance checkpoint first when it does not yet. A checkpoint
    /// admitted after the candidate's scan covers every page it read.
    fn cover_by_recovery_horizon(
        &self,
        candidate: &SealedRepackSource,
        scope: &MaintenanceScope<'_>,
    ) -> bool {
        let director = &self.parts.publication;
        candidate.covered_by(director.sealed_repack_horizon())
            || (self.maintenance_checkpoint(scope).is_some()
                && candidate.covered_by(director.sealed_repack_horizon()))
    }
}
