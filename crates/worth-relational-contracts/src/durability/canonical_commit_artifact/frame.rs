//! Fixed-width artifact header: layout, emission and verification. The
//! verification order is cost-ordered and version-first so bytes from any
//! other format version refuse as unknown rather than as malformed.

use super::coded_payload::StoredCanonicalPayload;
use super::frame_contract::MAXIMUM_ARTIFACT_BYTES;
use super::frame_refusal::RelationalCanonicalCommitArtifactFrameRefusal as Refusal;
use super::payload_digest::RelationalCanonicalCommitArtifactDigest as Digest;
use super::payload_digest::{
    RelationalCanonicalCommitArtifactDigestOwnerPort as _, RequestDigestDenial,
};
use crate::history::data::coordinates::CommitId;
use crate::publication::patch::data::PatchStreamPosition;

pub(super) const MAGIC: [u8; 8] = *b"WRTHRCCA";
// Version 12 carries field-authoring edits in the merged intent plan.
// Version 13 may store that same logical payload deduplicated (`coded_payload`).
pub const FORMAT_VERSION: u16 = 13;
/// Version 12 frames carry only logical payloads and remain readable.
pub const OLDEST_READABLE_VERSION: u16 = 12;
const VERSION_OFFSET: usize = 8;
use crate::durability::positioned_frame::{
    PositionedFrameHeader, PositionedFrameRefusal, PositionedFrameSpec,
};
pub use crate::durability::positioned_frame::{DIGEST_OFFSET, HEADER_LEN};

const SPEC: PositionedFrameSpec = PositionedFrameSpec {
    magic: MAGIC,
    version: FORMAT_VERSION,
    oldest_version: OLDEST_READABLE_VERSION,
    maximum_frame: Some(MAXIMUM_ARTIFACT_BYTES),
};
#[cfg(test)]
const LENGTH_OFFSET: usize = HEADER_LEN - 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanonicalCommitArtifactHeader {
    pub position: PatchStreamPosition,
    pub commit_id: CommitId,
    pub digest: Digest,
}

impl CanonicalCommitArtifactHeader {
    /// Header bytes for a payload of `payload_len` bytes. Encoding writes the
    /// digest slot last, once the payload exists, so callers pass a
    /// placeholder digest here and overwrite `DIGEST_OFFSET` afterwards.
    pub fn emit(&self, payload_len: u64) -> [u8; HEADER_LEN] {
        SPEC.emit(
            PositionedFrameHeader {
                first: self.position.0,
                second: self.commit_id.0,
                digest: *self.digest.as_bytes(),
            },
            payload_len,
        )
    }

    /// Verify one complete frame and return its header with the payload it
    /// covers. Nothing after the declared payload is accepted.
    ///
    /// Cost: O(1) header checks, then one SHA-256 pass over the payload.
    /// A coded payload proves its seal here; its logical digest is proven by
    /// the funded expansion that precedes readmission.
    pub fn verify(frame: &[u8]) -> Result<(Self, &[u8]), Refusal> {
        let (header, payload) = Self::inspect(frame)?;
        match StoredCanonicalPayload::classify(payload)? {
            StoredCanonicalPayload::Logical(payload) => {
                let computed = Digest::of_payload(header.position.0, header.commit_id.0, payload)?;
                header.require_digest(computed)?;
            }
            StoredCanonicalPayload::Coded { seal, operations } => {
                header
                    .require_seal(seal, operations, |_| Ok::<_, std::convert::Infallible>(()))
                    .unwrap_or_else(|never| match never {})?;
            }
        }
        Ok((header, payload))
    }

    /// The request-funded form of [`Self::verify`] for an inspected payload.
    pub fn verify_payload_for_request(
        &self,
        payload: &[u8],
        context: &mut worth_execution::MapKernelContext<'_, '_>,
    ) -> Result<(), RequestDigestDenial> {
        match StoredCanonicalPayload::classify(payload).map_err(RequestDigestDenial::Inner)? {
            StoredCanonicalPayload::Logical(payload) => {
                let computed = Digest::of_payload_for_request(
                    self.position.0,
                    self.commit_id.0,
                    payload,
                    context,
                )?;
                self.require_digest(computed)
                    .map_err(RequestDigestDenial::Inner)
            }
            StoredCanonicalPayload::Coded { seal, operations } => self
                .require_seal(seal, operations, |bytes| {
                    crate::execution::request_stage::checkpoint(context, bytes)
                        .map_err(|cause| RequestDigestDenial::Request(cause.into()))
                })?
                .map_err(RequestDigestDenial::Inner),
        }
    }

    fn require_seal<E>(
        &self,
        seal: &[u8; super::coded_payload::SEAL_LEN],
        operations: &[u8],
        charge: impl FnMut(u64) -> Result<(), E>,
    ) -> Result<Result<(), Refusal>, E> {
        super::coded_payload::require_coded_seal(
            self.position.0,
            self.commit_id.0,
            &self.digest,
            seal,
            operations,
            charge,
        )
    }

    pub fn require_digest(&self, computed: Digest) -> Result<(), Refusal> {
        if computed != self.digest {
            return Err(Refusal::DigestMismatch {
                recorded: self.digest,
                computed,
            });
        }
        Ok(())
    }

    pub fn inspect(frame: &[u8]) -> Result<(Self, &[u8]), Refusal> {
        let (header, payload) = SPEC.inspect(frame).map_err(frame_refusal)?;
        // Only version 13 introduced coded carriage; an older frame claiming
        // it is malformed, never reinterpreted.
        let version = u16::from_le_bytes([frame[VERSION_OFFSET], frame[VERSION_OFFSET + 1]]);
        if version < FORMAT_VERSION
            && matches!(
                StoredCanonicalPayload::classify(payload)?,
                StoredCanonicalPayload::Coded { .. }
            )
        {
            return Err(Refusal::InvalidPayloadShape);
        }
        Ok((
            Self {
                position: PatchStreamPosition(header.first),
                commit_id: CommitId(header.second),
                digest: Digest::recorded(header.digest),
            },
            payload,
        ))
    }
}

/// Read the recorded digest before a separately budgeted verification of the
/// actual original frame. This only reads the framing contract.
pub fn recorded_payload_digest(frame: &[u8]) -> Result<[u8; 32], Refusal> {
    CanonicalCommitArtifactHeader::inspect(frame).map(|(header, _)| *header.digest.as_bytes())
}

pub fn validate_frame_version(frame: &[u8]) -> Result<(), Refusal> {
    SPEC.validate_version(frame).map_err(frame_refusal)
}

fn frame_refusal(cause: PositionedFrameRefusal) -> Refusal {
    match cause {
        PositionedFrameRefusal::TruncatedHeader { available } => {
            Refusal::TruncatedHeader { available }
        }
        PositionedFrameRefusal::UnrecognizedMagic => Refusal::UnrecognizedMagic,
        PositionedFrameRefusal::InvalidVersion => Refusal::InvalidVersion,
        PositionedFrameRefusal::UnsupportedVersion(cause) => Refusal::UnsupportedVersion(cause),
        PositionedFrameRefusal::TruncatedPayload {
            declared,
            available,
        } => Refusal::TruncatedPayload {
            declared,
            available,
        },
        PositionedFrameRefusal::TrailingBytes {
            declared,
            available,
        } => Refusal::TrailingBytes {
            declared,
            available,
        },
        PositionedFrameRefusal::SizeLimit {
            declared_payload,
            maximum_frame,
        } => Refusal::SizeLimit {
            declared_payload,
            maximum_frame,
        },
    }
}

#[test]
fn content_artifact_ceiling_includes_header_and_refuses_before_payload_or_digest() {
    let mut header = CanonicalCommitArtifactHeader {
        position: PatchStreamPosition(1),
        commit_id: CommitId(1),
        digest: Digest::unsealed(),
    }
    .emit((MAXIMUM_ARTIFACT_BYTES - HEADER_LEN) as u64);
    assert!(matches!(
        CanonicalCommitArtifactHeader::verify(&header),
        Err(Refusal::TruncatedPayload { .. })
    ));
    let excessive = (MAXIMUM_ARTIFACT_BYTES - HEADER_LEN + 1) as u64;
    header[LENGTH_OFFSET..].copy_from_slice(&excessive.to_le_bytes());
    assert_eq!(
        CanonicalCommitArtifactHeader::verify(&header).unwrap_err(),
        Refusal::SizeLimit {
            declared_payload: excessive,
            maximum_frame: MAXIMUM_ARTIFACT_BYTES
        }
    );
}

#[test]
fn only_readable_artifact_versions_are_admitted_before_payload_checks() {
    for version in [10, 11, FORMAT_VERSION + 1] {
        let mut frame = MAGIC.to_vec();
        frame.extend(version.to_le_bytes());
        assert!(matches!(
            CanonicalCommitArtifactHeader::verify(&frame),
            Err(Refusal::UnsupportedVersion(_))
        ));
    }
    for version in [OLDEST_READABLE_VERSION, FORMAT_VERSION] {
        let mut readable = MAGIC.to_vec();
        readable.extend(version.to_le_bytes());
        assert!(matches!(
            CanonicalCommitArtifactHeader::verify(&readable),
            Err(Refusal::TruncatedHeader { .. })
        ));
    }
}
