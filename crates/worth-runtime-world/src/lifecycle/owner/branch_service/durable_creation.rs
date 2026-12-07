//! Durable sibling creation retains the original before either owner runs.
mod driving;
mod owner_forks;
mod preparation;
mod release;
mod selection;
mod state;
use super::*;
use crate::lifecycle::{RuntimeWorldHomeBranchCreationRequest, RuntimeWorldPreparationService};
use crate::publication::{ActiveAttemptCustody, RuntimeWorldCancellationToken};
use crate::recovery::ProductUnpublishedCause;
pub(crate) use state::WorldDurableCreationCustody;
use state::{CreationPhase, DurableCreationNativeSource};
impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(super) fn create_durable_product_branch(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        request: RuntimeWorldHomeBranchCreationRequest,
        cancellation: &RuntimeWorldCancellationToken,
    ) -> Result<RuntimeWorldBranchCreationOutcome, RuntimeWorldBranchAdmissionDenial> {
        self.precheck_fork(&request.source, &request.intent)?;
        let custody = self.prepare_durable_creation(execution, request, cancellation)?;
        self.drive_durable_creation(execution, custody, cancellation)
    }
    pub(super) fn drive_durable_creation(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        mut custody: ActiveAttemptCustody,
        cancellation: &RuntimeWorldCancellationToken,
    ) -> Result<RuntimeWorldBranchCreationOutcome, RuntimeWorldBranchAdmissionDenial> {
        let mut body = custody.loan_durable_creation();
        let answer =
            self.advance_durable_creation(execution, &mut custody, &mut body, cancellation);
        let phase = body.phase;
        let released = body.released.take();
        let no_effect = body.no_effect.take();
        custody.begin_publication();
        drop(body); // Restore original driver before materializing or abandoning the same seat.
        match (phase, answer) {
            (CreationPhase::Performed, Ok(())) => Ok(RuntimeWorldBranchCreationOutcome::Performed(
                custody.take_creation_response(),
            )),
            (CreationPhase::NoEffect, Err(_)) => Ok(RuntimeWorldBranchCreationOutcome::NoEffect(
                no_effect.expect("actual original no-effect proof"),
            )),
            (CreationPhase::Released, Ok(())) => {
                Ok(RuntimeWorldBranchCreationOutcome::ReleasedOriginal(
                    released.expect("actual release receipt"),
                ))
            }
            // The fork, judged again at selection, no longer fits: the
            // performed owners stay retained for an explicit decision.
            (
                CreationPhase::Prepared,
                Err(RuntimeWorldBranchAdmissionDenial::CrossBranchRefused),
            ) => Ok(RuntimeWorldBranchCreationOutcome::ProductUnpublished(
                custody.retain_creation(ProductUnpublishedCause::DestinationAdmissionDenied, None),
            )),
            (CreationPhase::ReopenRequired, _) => Ok(
                RuntimeWorldBranchCreationOutcome::ProductUnpublished(custody.retain_creation(
                    ProductUnpublishedCause::WorldOccurrenceReadmissionRequired,
                    None,
                )),
            ),
            (
                CreationPhase::Intent
                | CreationPhase::Owners
                | CreationPhase::Releasing
                | CreationPhase::Prepared
                | CreationPhase::Selected,
                Ok(()) | Err(_),
            ) => Ok(RuntimeWorldBranchCreationOutcome::ProductUnpublished(
                custody.retain_creation(ProductUnpublishedCause::OpenAttemptRetained, None),
            )),
            (CreationPhase::Performed | CreationPhase::Released, Err(_))
            | (CreationPhase::NoEffect, Ok(())) => {
                unreachable!("terminal agrees with original proof")
            }
        }
    }
}
