//! The digested artifact payload: the stream position bound to the
//! authoritative envelope projection. Emission borrows the live envelope;
//! decoding borrows the payload bytes and grants nothing until readmission.

use serde::Serialize;
use worth_relational_branch::internal_port as branch;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelopeOwnerPort as _;
pub mod seed;
pub(super) use seed::decode_payload;

use branch::history::data::canonical_commit_envelope::authoritative_artifact_encoding::AuthoritativeArtifactEnvelopeRef;
use branch::history::data::canonical_commit_envelope::text_wire::CanonicalEnvelopeWire;
use branch::history::data::canonical_commit_envelope::CanonicalCommitEnvelope;
use worth_relational_contracts::internal_port::publication::patch::data::patch_position::PatchStreamPosition;

#[derive(Serialize)]
pub(super) struct ArtifactPayloadRef<'a> {
    position: PatchStreamPosition,
    canonical: AuthoritativeArtifactEnvelopeRef<'a>,
    original_inputs:
        Option<&'a branch::history::data::canonical_commit_envelope::recorded_inputs::RecordedCanonicalInputs>,
}

/// Bytes of [`ArtifactPayloadRef`]'s named MessagePack map around its field
/// values: the three-entry map marker and each field name's string key.
pub(super) const FIELD_FRAMING_LEN: usize =
    1 + (1 + "position".len()) + (1 + "canonical".len()) + (1 + "original_inputs".len());

impl<'a> ArtifactPayloadRef<'a> {
    pub(super) fn new(
        position: PatchStreamPosition,
        envelope: &'a CanonicalCommitEnvelope,
    ) -> Self {
        Self {
            position,
            canonical: AuthoritativeArtifactEnvelopeRef::new(envelope),
            original_inputs: envelope.recorded_original_inputs(),
        }
    }
}

pub(super) struct ArtifactPayloadWire<'a> {
    pub(super) position: PatchStreamPosition,
    pub(super) canonical: CanonicalEnvelopeWire<
        worth_relational_contracts::internal_port::symbols::data::text_wire::SymbolSnapshotWire<'a>,
    >,
    pub(super) original_inputs: Option<
        branch::history::data::canonical_commit_envelope::recorded_inputs::RecordedCanonicalInputs,
    >,
}
