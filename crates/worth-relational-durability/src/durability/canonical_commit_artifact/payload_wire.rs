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

/// [`ArtifactPayloadRef`]'s named MessagePack map around its field values:
/// the three-entry map marker, then each field name as a fixstr key.
const MAP_MARKER: &[u8] = &[0x83];
const POSITION_KEY: &[u8] = b"\xa8position";
const CANONICAL_KEY: &[u8] = b"\xa9canonical";
const INPUTS_KEY: &[u8] = b"\xaforiginal_inputs";
pub(super) const FIELD_FRAMING_LEN: usize =
    MAP_MARKER.len() + POSITION_KEY.len() + CANONICAL_KEY.len() + INPUTS_KEY.len();

/// The logical payload [`ArtifactPayloadRef`] serializes, assembled from
/// its separately encoded field values.
pub(super) fn framed_payload<'a>(
    position: &'a [u8],
    canonical: &'a [u8],
    original_inputs: &'a [u8],
) -> [&'a [u8]; 7] {
    [
        MAP_MARKER,
        POSITION_KEY,
        position,
        CANONICAL_KEY,
        canonical,
        INPUTS_KEY,
        original_inputs,
    ]
}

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
