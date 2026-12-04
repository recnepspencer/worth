//! Fixed-width artifact header: layout, emission and verification. The
//! verification order is cost-ordered and version-first so bytes from any
//! other format version refuse as unknown rather than as malformed.

use super::frame_refusal::RelationalCanonicalCommitArtifactFrameRefusal as Refusal;
use super::payload_digest::RelationalCanonicalCommitArtifactDigest as Digest;
#[cfg(test)]
use super::payload_digest::RelationalCanonicalCommitArtifactDigestOwnerPort as _;
use super::payload_digest::RequestDigestDenial;
use super::value_table_payload;
use crate::history::data::coordinates::CommitId;
use crate::publication::patch::data::PatchStreamPosition;

pub(super) const MAGIC: [u8; 8] = *b"WRTHRCCA";
/// Version 14 carries one normalized commit value table.
pub const FORMAT_VERSION: u16 = 15;
use crate::durability::positioned_frame::{
    PositionedFrameHeader, PositionedFrameRefusal, PositionedFrameSpec,
};
pub use crate::durability::positioned_frame::{DIGEST_OFFSET, HEADER_LEN};

const SPEC: PositionedFrameSpec = PositionedFrameSpec {
    magic: MAGIC,
    version: FORMAT_VERSION,
    oldest_version: FORMAT_VERSION,
    maximum_frame: None,
};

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
    /// The stored payload proves its seal here. Its logical digest is proven by
    /// the funded expansion that precedes readmission.
    pub fn verify(frame: &[u8]) -> Result<(Self, &[u8]), Refusal> {
        let (header, payload) = Self::inspect(frame)?;
        let (seal, body) = value_table_payload::split(payload)?;
        header
            .require_seal(seal, body, |_| Ok::<_, std::convert::Infallible>(()))
            .unwrap_or_else(|never| match never {})?;
        Ok((header, payload))
    }

    /// The request-funded form of [`Self::verify`] for an inspected payload.
    pub fn verify_payload_for_request(
        &self,
        payload: &[u8],
        context: &mut worth_execution::MapKernelContext<'_, '_>,
    ) -> Result<(), RequestDigestDenial> {
        let (seal, body) =
            value_table_payload::split(payload).map_err(RequestDigestDenial::Inner)?;
        self.require_seal(seal, body, |bytes| {
            crate::execution::request_stage::checkpoint(context, bytes)
                .map_err(|cause| RequestDigestDenial::Request(cause.into()))
        })?
        .map_err(RequestDigestDenial::Inner)
    }

    fn require_seal<E>(
        &self,
        seal: &[u8; value_table_payload::SEAL_LEN],
        operations: &[u8],
        charge: impl FnMut(u64) -> Result<(), E>,
    ) -> Result<Result<(), Refusal>, E> {
        value_table_payload::require_seal(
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
        PositionedFrameRefusal::SizeLimit { .. } => {
            unreachable!("canonical commit framing has no fixed byte ceiling")
        }
    }
}

#[test]
fn large_declared_payload_requires_the_actual_bytes() {
    let header = CanonicalCommitArtifactHeader {
        position: PatchStreamPosition(1),
        commit_id: CommitId(1),
        digest: Digest::unsealed(),
    };
    for declared in [32 << 20, 256 << 20, u64::MAX] {
        assert_eq!(
            CanonicalCommitArtifactHeader::verify(&header.emit(declared)).unwrap_err(),
            Refusal::TruncatedPayload {
                declared,
                available: 0
            }
        );
    }
}

#[test]
fn only_readable_artifact_versions_are_admitted_before_payload_checks() {
    for version in [10, 11, 12, 13, 14, FORMAT_VERSION + 1] {
        let mut frame = MAGIC.to_vec();
        frame.extend(version.to_le_bytes());
        assert!(matches!(
            CanonicalCommitArtifactHeader::verify(&frame),
            Err(Refusal::UnsupportedVersion(_))
        ));
    }
    {
        let mut readable = MAGIC.to_vec();
        readable.extend(FORMAT_VERSION.to_le_bytes());
        assert!(matches!(
            CanonicalCommitArtifactHeader::verify(&readable),
            Err(Refusal::TruncatedHeader { .. })
        ));
    }
}
