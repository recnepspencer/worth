//! Publish one positioned Native branch transition under its original execution.
use super::publication_failure::{self, no_effect, unavailable};
use super::{StoreJournalMedium, PUBLICATION_DEADLINE_MILLIS};
use worth_execution::{
    ExecutionInterruptionView, ExecutionInterruptionViewDenial, ExecutionRequest, WorkCeilingDenial,
};
use worth_relational::facade::durability::{
    DurablePublicationFate as Fate, RelationalBranchTransitionArtifact,
    RelationalDurableMediumFailure as Medium, RelationalDurableMediumStop as Stop,
};
use worth_relational::facade::transactions::RelationalExecutionDenialCause;
use worth_store::physical_runtime::{OrderedJournalPublication, PhysicalMutationDeadline};

impl StoreJournalMedium {
    pub(super) fn publish_branch_transition(
        &self,
        artifact: &RelationalBranchTransitionArtifact,
        request: &ExecutionRequest<'_, '_>,
    ) -> Fate<Medium> {
        let Some(serving) = self.serving.as_ref() else {
            return no_effect(Stop::Unavailable);
        };
        let journal = match serving.branch_transitions() {
            Ok(journal) => journal,
            Err(denial) => return unavailable(denial),
        };
        let Some(deadline) = PhysicalMutationDeadline::after_milliseconds(
            request
                .deadline()
                .map_or(PUBLICATION_DEADLINE_MILLIS, |deadline| {
                    deadline
                        .remaining()
                        .as_millis()
                        .min(u128::from(PUBLICATION_DEADLINE_MILLIS)) as u64
                }),
        ) else {
            return no_effect(Stop::DeadlineElapsed);
        };
        let bytes = artifact.as_bytes();
        let interruption = match account_publication(request, bytes.len() as u64) {
            Ok(interruption) => interruption,
            Err(failure) => return no_effect(failure),
        };
        let publication = match OrderedJournalPublication::new_for_request(
            artifact.sequence().0,
            bytes,
            self.placement,
            deadline,
            request,
        ) {
            Ok(publication) => publication,
            Err(cause) => return no_effect(Stop::Request(cause.into())),
        };
        match journal.publish_after_writer_in(publication, interruption) {
            Ok(_) => Fate::Committed,
            Err(failure) => publication_failure::journal(failure),
        }
    }
}

fn account_publication(
    request: &ExecutionRequest<'_, '_>,
    payload_bytes: u64,
) -> Result<ExecutionInterruptionView, Medium> {
    let units = payload_bytes
        .checked_mul(3)
        .ok_or(Stop::CapacityExhausted)?;
    request
        .in_scope(|lease| {
            let (result, _) = request
                .run_native_with_checkpoint(|context| {
                    if context.has_accounting() {
                        context
                            .checkpoint(units)
                            .map_err(WorkCeilingDenial::Stopped)
                            .map_err(stopped)?;
                    }
                    context
                        .retain_interruption_view(lease)
                        .map_err(|cause| match cause {
                            ExecutionInterruptionViewDenial::Request(cause) => stopped(cause),
                            ExecutionInterruptionViewDenial::Backing(cause) => {
                                Medium::caused_by(Stop::CapacityExhausted, cause)
                            }
                        })
                })
                .map_err(stopped)?;
            result
        })
        .map_err(stopped)?
}

fn stopped(cause: impl Into<RelationalExecutionDenialCause>) -> Medium {
    Stop::Request(cause.into()).into()
}
