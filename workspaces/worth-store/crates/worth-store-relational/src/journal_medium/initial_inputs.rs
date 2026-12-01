//! Native's finite initialization artifact has one actual anchored durable step.
use super::{publication_failure, StoreJournalMedium};
use worth_execution::ExecutionRequest;
use worth_relational::facade::durability::{
    DurablePublicationFate as Fate, RelationalDurableMediumFailure, RelationalDurableMediumStop,
    RelationalInitialInputsPublicationDetail as Detail, RelationalSourceInitialInputsArtifact,
};
use worth_store::physical_runtime::{
    AnchoredRecordName, AnchoredRecordPublication, PhysicalMutationDeadline,
};

impl StoreJournalMedium {
    pub(super) fn publish_original_initial_inputs(
        &self,
        artifact: &RelationalSourceInitialInputsArtifact,
        request: &ExecutionRequest<'_, '_>,
    ) -> Fate<Detail> {
        if let Err(cause) = request.consult() {
            return Fate::ProvenNoEffect {
                detail: Detail::Request(cause.into()),
            };
        }
        let records = match self.serving().anchored_records() {
            Ok(records) => records,
            Err(cause) => {
                return Fate::ProvenNoEffect {
                    detail: Detail::Physical(RelationalDurableMediumFailure::caused_by(
                        RelationalDurableMediumStop::Unavailable,
                        cause,
                    )),
                }
            }
        };
        let milliseconds = request.deadline().map_or(30_000, |deadline| {
            deadline.remaining().as_millis().min(30_000) as u64
        });
        let Some(deadline) = PhysicalMutationDeadline::after_milliseconds(milliseconds) else {
            return Fate::ProvenNoEffect {
                detail: Detail::Physical(RelationalDurableMediumStop::DeadlineElapsed.into()),
            };
        };
        let publication = match AnchoredRecordPublication::new_for_request(
            AnchoredRecordName::new("relational.initial-inputs").expect("static Native anchor"),
            artifact.revision() - 1,
            artifact.as_bytes(),
            self.placement,
            deadline,
            request,
        ) {
            Ok(publication) => publication,
            Err(cause) => {
                return Fate::ProvenNoEffect {
                    detail: Detail::Request(cause.into()),
                }
            }
        };
        match records.publish(publication) {
            Ok(_) => Fate::Committed,
            Err(failure) => physical(publication_failure::anchored(failure)),
        }
    }
}
fn physical(fate: Fate<RelationalDurableMediumFailure>) -> Fate<Detail> {
    match fate {
        Fate::Committed => Fate::Committed,
        Fate::ProvenNoEffect { detail } => Fate::ProvenNoEffect {
            detail: Detail::Physical(detail),
        },
        Fate::Indeterminate { detail } => Fate::Indeterminate {
            detail: Detail::Physical(detail),
        },
    }
}
