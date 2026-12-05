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
use crate::physical_runtime::record_serving::publication::SealedRepackSource;
use crate::physical_runtime::{
    AdmittedRecordPlacementPolicy, PhysicalMutationOutcome, PhysicalMutationPreparationSuccess,
    SealedGeneration,
};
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
        use worth_execution::WorkCeilingDenial;
        let stepped = super::request_lease::with_request_lease(request, |lease| {
            request.run_native_with_checkpoint(|context| {
                if context.has_accounting() {
                    context.checkpoint(1)
                } else {
                    context.poll()
                }
                .map_err(WorkCeilingDenial::Stopped)?;
                let interruption = context
                    .retain_interruption_view(lease)
                    .ok()
                    .map(std::sync::Arc::new);
                Ok(self.maintenance_checkpoint(interruption.as_ref()).is_some())
            })
        })
        .and_then(|stepped| stepped)?;
        stepped.0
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
        use worth_execution::WorkCeilingDenial;
        let mut pass = PhysicalSealedPageRepackPass {
            repacked_generations: 0,
            end: PhysicalSealedPageRepackPassEnd::Idle,
        };
        let ceiling = ceiling.map(|limit| limit.0);
        let stepped = super::request_lease::with_request_lease(request, |lease| {
            request.run_native_with_checkpoint(|context| {
                let interruption = context
                    .retain_interruption_view(lease)
                    .ok()
                    .map(std::sync::Arc::new);
                let mut admit = || {
                    if context.has_accounting() {
                        context.checkpoint(1)
                    } else {
                        context.poll()
                    }
                    .map_err(WorkCeilingDenial::Stopped)
                };
                self.repack_checked(
                    placement,
                    max_generations,
                    ceiling,
                    trailing_checkpoint,
                    &mut pass,
                    &mut admit,
                    interruption.as_ref(),
                )
            })
        })
        .and_then(|stepped| stepped)
        .map_err(|stop| (pass, stop))?;
        stepped.0.map_err(|stop| (pass, stop))?;
        Ok(pass)
    }

    /// Runs the pass's steps and, when `trailing_checkpoint` is set, completes
    /// the checkpoint that lets reclaim retire what they vacated. A pass whose
    /// generations stay uncovered for retirement ends `Refused`.
    #[allow(clippy::too_many_arguments)]
    fn repack_checked<Stop>(
        &self,
        placement: AdmittedRecordPlacementPolicy,
        max_generations: u64,
        ceiling: Option<SealedGeneration>,
        trailing_checkpoint: bool,
        pass: &mut PhysicalSealedPageRepackPass,
        admit: &mut impl FnMut() -> Result<(), Stop>,
        interruption: Option<&std::sync::Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> Result<(), Stop> {
        let stepped = self.repack_steps(
            placement,
            max_generations,
            ceiling,
            pass,
            admit,
            interruption,
        );
        if trailing_checkpoint
            && pass.repacked_generations > 0
            && self.maintenance_checkpoint(interruption).is_none()
        {
            pass.end = PhysicalSealedPageRepackPassEnd::Refused;
        }
        stepped
    }

    fn repack_steps<Stop>(
        &self,
        placement: AdmittedRecordPlacementPolicy,
        max_generations: u64,
        ceiling: Option<SealedGeneration>,
        pass: &mut PhysicalSealedPageRepackPass,
        admit: &mut impl FnMut() -> Result<(), Stop>,
        interruption: Option<&std::sync::Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> Result<(), Stop> {
        use crate::physical_runtime::record_serving::publication::SealedRepackSelection;
        let director = &self.parts.publication;
        let submission = self.record_submission();
        loop {
            if pass.repacked_generations >= max_generations {
                pass.end = PhysicalSealedPageRepackPassEnd::BudgetExhausted;
                return Ok(());
            }
            admit()?;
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
            admit()?;
            let request = self
                .cover_by_recovery_horizon(&candidate, interruption)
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
        interruption: Option<&std::sync::Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> bool {
        let director = &self.parts.publication;
        candidate.covered_by(director.sealed_repack_horizon())
            || (self.maintenance_checkpoint(interruption).is_some()
                && candidate.covered_by(director.sealed_repack_horizon()))
    }
}
