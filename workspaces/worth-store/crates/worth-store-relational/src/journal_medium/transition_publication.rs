//! Publish one positioned Native branch transition under its original execution.
use super::{StoreJournalMedium, PUBLICATION_DEADLINE_MILLIS};
use worth_execution::{
    ExecutionInterruptionView, ExecutionInterruptionViewDenial, ExecutionRequest, WorkCeilingDenial,
};
use worth_relational::facade::durability::{
    DurablePublicationFate as Fate, RelationalBranchTransitionArtifact,
};
use worth_store::physical_runtime::{
    OrderedJournalOperationFailure, OrderedJournalPublication,
    OrderedJournalPublicationFailure as Failure, PhysicalMutationDeadline,
};

impl StoreJournalMedium {
    pub(super) fn publish_branch_transition(
        &self,
        artifact: &RelationalBranchTransitionArtifact,
        request: &ExecutionRequest<'_, '_>,
    ) -> Fate<String> {
        let Some(serving) = self.serving.as_ref() else {
            return no_effect("Native Store medium was retired");
        };
        let Ok(journal) = serving.branch_transitions() else {
            return no_effect("Native branch transition journal is unavailable");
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
            return no_effect("Native branch transition deadline elapsed");
        };
        let bytes = artifact.as_bytes();
        let interruption = match account_publication(request, bytes.len() as u64) {
            Ok(interruption) => interruption,
            Err(detail) => return no_effect(detail),
        };
        let publication = match OrderedJournalPublication::new_for_request(
            artifact.sequence().0,
            bytes,
            self.placement,
            deadline,
            request,
        ) {
            Ok(publication) => publication,
            Err(cause) => return no_effect(cause.to_string()),
        };
        match journal.publish_after_writer_in(publication, interruption) {
            Ok(_) => Fate::Committed,
            Err(cause) => classify(cause),
        }
    }
}

fn account_publication(
    request: &ExecutionRequest<'_, '_>,
    payload_bytes: u64,
) -> Result<ExecutionInterruptionView, String> {
    let units = payload_bytes
        .checked_mul(3)
        .ok_or("Native branch journal work overflow")?;
    request
        .in_scope(|lease| {
            let (result, _) = request
                .run_native_with_checkpoint(|context| {
                    if context.has_accounting() {
                        context
                            .checkpoint(units)
                            .map_err(WorkCeilingDenial::Stopped)
                            .map_err(|cause| cause.to_string())?;
                    }
                    context
                        .retain_interruption_view(lease)
                        .map_err(|cause| match cause {
                            ExecutionInterruptionViewDenial::Request(cause) => cause.to_string(),
                            ExecutionInterruptionViewDenial::Backing(cause) => cause.to_string(),
                        })
                })
                .map_err(|cause| cause.to_string())?;
            result
        })
        .map_err(|cause| cause.to_string())?
}

fn no_effect(detail: impl Into<String>) -> Fate<String> {
    Fate::ProvenNoEffect {
        detail: detail.into(),
    }
}

fn classify(cause: Failure) -> Fate<String> {
    match cause {
        Failure::OwnedStart(cause) => match *cause {
            OrderedJournalOperationFailure::OriginalRequestStopped(stop) => {
                no_effect(WorkCeilingDenial::Stopped(stop).to_string())
            }
            OrderedJournalOperationFailure::Busy => {
                no_effect("Native branch transition journal is busy")
            }
            _ => unresolved(),
        },
        Failure::EmptyPayload => no_effect("Native branch transition payload is empty"),
        Failure::PositionGap { .. } => no_effect("Native branch transition sequence has a gap"),
        Failure::PositionConflict(_) => {
            no_effect("Native branch transition sequence is already occupied")
        }
        Failure::AnchorTableFull => no_effect("Store journal anchor table is full"),
        Failure::Batch(_)
        | Failure::Idempotency(_)
        | Failure::Preparation(_)
        | Failure::ProvenNoEffect(_)
        | Failure::Read(_) => {
            no_effect("Store refused the Native branch transition before publication")
        }
        _ => unresolved(),
    }
}

fn unresolved() -> Fate<String> {
    Fate::Indeterminate {
        detail: "Native branch transition journal requires recovery".into(),
    }
}
