use crate::durability::canonical_commit_artifact::payload_digest::RelationalCanonicalCommitArtifactDigest;

/// Why bytes are not an intact canonical commit artifact frame. Every
/// variant refuses before the payload is decoded; none is retried or
/// reinterpreted under another format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RelationalCanonicalCommitArtifactFrameRefusal {
    /// The bytes end before the fixed-width header does.
    TruncatedHeader {
        available: usize,
    },
    /// The leading bytes are not the artifact magic.
    UnrecognizedMagic,
    /// The frame names an artifact format version this build does not read.
    UnsupportedVersion(worth_foundational::facade::BoundaryProtocolUnsupportedVersion),
    InvalidVersion,
    InvalidPayloadShape,
    /// Fewer payload bytes follow the header than it declares.
    TruncatedPayload {
        declared: u64,
        available: u64,
    },
    /// More bytes follow the header than the declared payload.
    TrailingBytes {
        declared: u64,
        available: u64,
    },
    /// The payload does not hash to the digest the header records.
    DigestMismatch {
        recorded: RelationalCanonicalCommitArtifactDigest,
        computed: RelationalCanonicalCommitArtifactDigest,
    },
    /// A normalized payload's bytes do not match the seal binding them to
    /// the header position, commit and logical digest.
    SealMismatch,
}

impl std::fmt::Display for RelationalCanonicalCommitArtifactFrameRefusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TruncatedHeader { available } => write!(
                formatter,
                "canonical commit artifact header truncated at {available} bytes"
            ),
            Self::UnrecognizedMagic => {
                formatter.write_str("bytes are not a canonical commit artifact")
            }
            Self::UnsupportedVersion(reason) => write!(formatter, "canonical commit artifact version {} is unsupported ({:?})", reason.produced().get(), reason.posture()),
            Self::InvalidVersion => formatter.write_str("canonical commit artifact version zero is invalid"),
            Self::InvalidPayloadShape => formatter.write_str("canonical commit payload shape is malformed"),
            Self::TruncatedPayload {
                declared,
                available,
            } => write!(
                formatter,
                "canonical commit artifact payload truncated: {available} of {declared} bytes"
            ),
            Self::TrailingBytes {
                declared,
                available,
            } => write!(
                formatter,
                "canonical commit artifact carries {available} payload bytes but declares {declared}"
            ),
            Self::DigestMismatch { recorded, computed } => write!(
                formatter,
                "canonical commit artifact payload digest {computed:?} differs from recorded {recorded:?}"
            ),
            Self::SealMismatch => {
                formatter.write_str("canonical commit artifact normalized payload seal differs")
            }
        }
    }
}

impl std::error::Error for RelationalCanonicalCommitArtifactFrameRefusal {}
