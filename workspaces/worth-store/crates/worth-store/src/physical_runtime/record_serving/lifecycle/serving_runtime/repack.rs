//! Bounded sealed-page repacking, scheduled by Home maintenance.
//!
//! Each step selects one sparse sealed segment generation, completes a fuzzy
//! Store checkpoint (so the WAL images of the pages it vacates precede the
//! recovery basis and never become redo targets of unrouted pages), and runs
//! one repack: the generation's live records move to fresh tail pages and its
//! pages leave segment membership in the same root step. The file is then a
//! displaced artifact the reclaim pass deletes once no live root, pin, lease
//! or reader reaches the roots that named it. Every step is funded through the
//! caller's request; foreground commits never run it.

use super::evacuation::{mutation_key, mutation_request};
use super::ServingPhysicalRuntime;
use crate::physical_runtime::{
    AdmittedRecordPlacementPolicy, PhysicalMutationOutcome, PhysicalMutationPreparationSuccess,
};
use worth_proof::TransitionOutcome;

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
    /// Repacks at most `max_generations` sparse sealed generations, each step
    /// funded through `request`. An interruption reports progress so far.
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
        use worth_execution::WorkCeilingDenial;
        let mut pass = PhysicalSealedPageRepackPass {
            repacked_generations: 0,
            end: PhysicalSealedPageRepackPassEnd::Idle,
        };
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

    fn repack_checked<Stop>(
        &self,
        placement: AdmittedRecordPlacementPolicy,
        max_generations: u64,
        pass: &mut PhysicalSealedPageRepackPass,
        admit: &mut impl FnMut() -> Result<(), Stop>,
        interruption: Option<&std::sync::Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> Result<(), Stop> {
        use crate::physical_runtime::record_serving::publication::SealedRepackSelection;
        let director = &self.parts.publication;
        let submission = self.record_submission();
        let ceiling = director.current_tail_generation();
        loop {
            if pass.repacked_generations >= max_generations {
                pass.end = PhysicalSealedPageRepackPassEnd::BudgetExhausted;
                return Ok(());
            }
            admit()?;
            let target = match director.next_sealed_page_repack(ceiling) {
                Ok(SealedRepackSelection::Candidate(target)) => target,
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
                .evacuation_checkpoint(interruption)
                .and_then(|_| mutation_key(&submission))
                .and_then(|key| mutation_request(&key));
            let Some(request) = request else {
                pass.end = PhysicalSealedPageRepackPassEnd::Refused;
                return Ok(());
            };
            let repacked = match director
                .prepare_sealed_page_repack(placement, request, target)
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
}
