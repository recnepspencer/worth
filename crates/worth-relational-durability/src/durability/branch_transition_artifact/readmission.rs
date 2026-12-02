use worth_execution::ExecutionRequest;
use worth_relational_branch::internal_port::branch::transition::positioned::{
    PositionedBranchTransition, PositionedBranchTransitionOwnerPort as _,
};
use worth_relational_branch::internal_port::history::data::caller_association::RelationalCallerAssociationOwnerPort as _;
use worth_relational_contracts::internal_port as contracts;

use super::frame::BranchTransitionArtifactHeader;
use super::payload_wire::{TransitionPayloadRef, TransitionPayloadWire};
use super::{
    RelationalBranchTransitionArtifact, RelationalBranchTransitionArtifactRefusal as Refusal,
};
use contracts::durability::artifact_canonical_payload::is_canonical_payload;
use worth_relational_branch::internal_port::branch::transition::record::RelationalBranchTransition;

impl RelationalBranchTransitionArtifact {
    /// Read original owned bytes without reencoding or losing their grant during admission.
    pub(crate) fn readmit_owned(
        bytes: worth_execution::ExecutionImmutableBytes,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<PositionedBranchTransition, Refusal> {
        Self::readmit(bytes.bytes(), execution)
    }
    /// The only door from artifact bytes back to a positioned transition.
    ///
    /// Phases, cheapest first, each refusing before the next runs: request
    /// liveness; frame, version, length and digest; payload decode; header
    /// agreement with the payload; a sequence of at least one; the canonical
    /// runtime frame of a fork's source head; and finally a canonical-form
    /// check that the payload is exactly the transition's encoding.
    ///
    /// Readmission checks the artifact alone. Whether the transition applies
    /// to a branch is decided when recovery replays it.
    ///
    /// Cost: O(payload bytes) for the digest, decode and canonical check.
    pub fn readmit(
        bytes: &[u8],
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<PositionedBranchTransition, Refusal> {
        contracts::execution::request_custody::check_request(execution)
            .map_err(Refusal::Request)?;
        let (header, payload) = BranchTransitionArtifactHeader::verify(bytes)?;
        let raw =
            contracts::durability::canonical_commit_artifact::borrowed_payload::BorrowedPayload(
                payload,
            )
            .field("caller_association", execution)
            .map_err(|_| Refusal::NonCanonicalPayload)?;
        let association_memory = if raw.0 == [0xc0] {
            None
        } else {
            let count = raw
                .octets(execution)
                .map_err(|_| Refusal::NonCanonicalPayload)?
                .len();
            if count == 0 || count > worth_relational_branch::internal_port::history::data::caller_association::RelationalCallerAssociation::MAX_LEN {
                return Err(Refusal::NonCanonicalPayload);
            }
            let bytes =
                worth_relational_branch::internal_port::history::data::caller_association::RelationalCallerAssociation::retained_allocation_bytes(count)
                    .ok_or(Refusal::NonCanonicalPayload)?;
            execution
                .reserve_retained_memory(bytes)
                .map_err(|cause| Refusal::Request(cause.into()))?
        };
        let wire: TransitionPayloadWire =
            rmp_serde::from_slice(payload).map_err(|error| Refusal::PayloadDecode {
                detail: error.to_string(),
            })?;
        check_header_agreement(&header, &wire)?;
        if wire.sequence.0 == 0 {
            return Err(Refusal::SequenceZero);
        }
        check_canonical_frame(&wire.transition)?;
        let positioned =
            PositionedBranchTransition::admit(wire.sequence, wire.follows, wire.transition)
                .with_schema_carrier(wire.schema_carrier)
                .with_caller_association(
                    wire.caller_association
                        .map(|association| association.with_decoded_memory(association_memory)),
                )
                .with_recorded_artifact_digest(Some(*header.digest.as_bytes()));
        if !is_canonical_payload(&TransitionPayloadRef::new(&positioned), payload) {
            return Err(Refusal::NonCanonicalPayload);
        }
        Ok(positioned)
    }
}

fn check_header_agreement(
    header: &BranchTransitionArtifactHeader,
    wire: &TransitionPayloadWire,
) -> Result<(), Refusal> {
    if header.sequence != wire.sequence {
        return Err(Refusal::SequenceDisagreement {
            header: header.sequence,
            payload: wire.sequence,
        });
    }
    if header.follows != wire.follows {
        return Err(Refusal::FollowsDisagreement {
            header: header.follows,
            payload: wire.follows,
        });
    }
    Ok(())
}

/// A fork or navigation records its head in the canonical runtime frame; a
/// head bound to any live runtime is not durable history.
fn check_canonical_frame(transition: &RelationalBranchTransition) -> Result<(), Refusal> {
    match transition {
        RelationalBranchTransition::Fork { source_head, .. }
        | RelationalBranchTransition::RetainedFork { source_head, .. }
        | RelationalBranchTransition::Navigate {
            head: source_head, ..
        } => {
            if source_head.runtime_instance_id()
                != contracts::branch::reference_checkpoint_data::CANONICAL_RUNTIME_INSTANCE_ID
            {
                Err(Refusal::SourceHeadOutsideCanonicalFrame {
                    runtime_instance_id: source_head.runtime_instance_id(),
                })
            } else {
                Ok(())
            }
        }
        RelationalBranchTransition::Archive { .. }
        | RelationalBranchTransition::DeletionRequested { .. }
        | RelationalBranchTransition::Delete { .. } => Ok(()),
    }
}
