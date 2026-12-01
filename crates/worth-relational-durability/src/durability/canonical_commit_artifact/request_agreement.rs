//! Original-request control for the SAME positioned authoritative payload grammar.
use super::RelationalCanonicalCommitArtifact as Artifact;
use branch::history::commit::payload_commitment::digest_envelope_in_context;
use branch::history::commit::payload_commitment::writer::{in_context, write_commitment};
use branch::history::data::canonical_commit_envelope::CanonicalCommitEnvelope;
use branch::history::data::positioned_canonical_commit::PositionedCanonicalCommit;
use contracts::durability::canonical_commit_artifact::readmission_refusal::RelationalCanonicalCommitArtifactRefusal as Refusal;
use contracts::durability::data::recovery_stop::RelationalRecoveryStop as Stop;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_relational_branch::internal_port as branch;
use worth_relational_contracts::internal_port as contracts;

impl Artifact {
    /// The canonical leaf of a verified frame's LOGICAL payload. A coded
    /// carriage first expands under this request and re-proves its digest.
    pub(crate) fn canonical_leaf_from_verified_frame(
        bytes: &[u8],
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<[u8; 32], Stop> {
        let corrupt = |detail: String| -> Stop {
            contracts::durability::data::recovery_errors::DurabilityError::new(
                contracts::durability::data::recovery_errors::RecoveryFailureClass::CorruptCanonicalArtifact,
                detail,
            )
            .into()
        };
        let refusal = |cause| match cause {
            Refusal::Request(cause) => Stop::Request(cause),
            cause => corrupt(format!("verified canonical commitment: {cause:?}")),
        };
        let (header, stored) =
            contracts::durability::canonical_commit_artifact::frame::CanonicalCommitArtifactHeader::inspect(bytes)
                .map_err(|cause| corrupt(format!("verified canonical frame: {cause:?}")))?;
        let logical = in_context(request, |context| {
            super::coded_frame::expand_stored(&header, stored, request, context).map_err(refusal)
        })?;
        let payload = logical
            .as_ref()
            .map_or(stored, worth_execution::ExecutionImmutableBytes::bytes);
        let canonical =
            contracts::durability::canonical_commit_artifact::borrowed_payload::BorrowedPayload(
                payload,
            )
            .field("canonical", request)
            .map_err(refusal)?;
        in_context(request, |context| {
            let hash = write_commitment(Sha256::new(), context, |sink| sink.bytes(canonical.0))?;
            Ok(hash.finalize().into())
        })
    }
    pub fn matches_positioned_payload_for_request(
        original: &PositionedCanonicalCommit,
        candidate: &Arc<CanonicalCommitEnvelope>,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<bool, Stop> {
        in_context(request, |context| {
            context
                .poll()
                .map_err(|cause| Stop::Request(cause.into()))?;
            if Arc::ptr_eq(original.canonical_arc(), candidate) {
                return Ok(true);
            }
            // Both passes debit one context from the original request.
            let digest = |envelope, context: &mut _| {
                digest_envelope_in_context(original.position(), envelope, context)
            };
            let expected = digest(original.envelope(), context)?;
            let actual = digest(candidate, context)?;
            Ok(expected == actual)
        })
    }
}
