//! Original-request control for the SAME positioned authoritative payload grammar.
use super::RelationalCanonicalCommitArtifact as Artifact;
use branch::history::commit::payload_commitment::writer::in_context;
use branch::history::commit::payload_commitment::{
    digest_envelope_in_context, payload_commitment_in_context,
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
    /// [`Self::matches_positioned_payload_for_request`] answering, on
    /// agreement, the original's authoritative envelope leaf. A decoded
    /// original proved canonical against its frame payload carries exactly
    /// that leaf as its canonical field hash, so capture keeps the leaf the
    /// agreement already folded instead of expanding the frame a second time.
    /// Same passes as the boolean agreement: O(encoded original + candidate).
    pub fn agreed_envelope_leaf_for_request(
        original: &PositionedCanonicalCommit,
        candidate: &Arc<CanonicalCommitEnvelope>,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Option<[u8; 32]>, Stop> {
        in_context(request, |context| {
            context
                .poll()
                .map_err(|cause| Stop::Request(cause.into()))?;
            let expected =
                payload_commitment_in_context(original.position(), original.envelope(), context)?;
            let agrees = Arc::ptr_eq(original.canonical_arc(), candidate)
                || expected.digest
                    == digest_envelope_in_context(original.position(), candidate, context)?;
            Ok(agrees.then_some(expected.envelope_leaf))
        })
    }
}
