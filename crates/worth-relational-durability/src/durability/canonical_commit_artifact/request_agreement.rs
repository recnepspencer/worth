//! Original-request control for the SAME positioned authoritative payload grammar.
use super::RelationalCanonicalCommitArtifact as Artifact;
use branch::history::commit::payload_commitment::writer::in_context;
use branch::history::commit::payload_commitment::{
    digest_envelope_in_context, payload_commitment_for_request,
};
use branch::history::data::canonical_commit_envelope::CanonicalCommitEnvelope;
use branch::history::data::positioned_canonical_commit::PositionedCanonicalCommit;
use contracts::durability::data::recovery_stop::RelationalRecoveryStop as Stop;
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_relational_branch::internal_port as branch;
use worth_relational_contracts::internal_port as contracts;

impl Artifact {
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

    /// The resident owner's authoritative envelope leaf when this frame is
    /// exactly that owner's positioned canonical payload, without decoding it.
    ///
    /// The frame's logical payload streams once into its field digest, proving
    /// the header digest without buffering the expansion. The resident's
    /// positioned payload commitment, which covers every authoritative field
    /// and the recorded original inputs, must then equal that same digest.
    /// Memory is the held frame plus the value table and serializer stacks;
    /// no decoded twin or expanded payload is ever allocated.
    /// O(stored + logical + encoded resident) work, charged to the request.
    pub fn resident_envelope_leaf_for_request(
        &self,
        resident: &CanonicalCommitEnvelope,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Option<[u8; 32]>, Stop> {
        self.frame
            .verify_logical_payload(request)
            .map_err(logical_stop)?;
        let commitment = payload_commitment_for_request(self.position(), resident, request)?;
        Ok((commitment.digest == *self.payload_digest().as_bytes())
            .then_some(commitment.envelope_leaf))
    }
}

fn logical_stop(
    cause: contracts::durability::canonical_commit_artifact::readmission_refusal::RelationalCanonicalCommitArtifactRefusal,
) -> Stop {
    use contracts::durability::canonical_commit_artifact::readmission_refusal::RelationalCanonicalCommitArtifactRefusal as Refusal;
    use contracts::durability::data::recovery_errors::{DurabilityError, RecoveryFailureClass};
    match cause {
        Refusal::Request(cause) => Stop::Request(cause),
        cause => Stop::Durability(DurabilityError::new(
            RecoveryFailureClass::CorruptCanonicalArtifact,
            format!("original canonical frame refused: {cause:?}"),
        )),
    }
}
