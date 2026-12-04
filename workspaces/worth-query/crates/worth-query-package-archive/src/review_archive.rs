//! Versioned carriage of an offline merge review and its authored history.
//!
//! Query and Store own the meaning of these sections. Archive integrity grants
//! neither source trust nor authority to change a Home.

use sha2::{Digest, Sha256};

mod archive_readmit;
mod branch_delta;
use archive_readmit::verify_packet_digest_and_epoch;
pub use branch_delta::{
    decode_review_branch_delta, encode_review_branch_delta, review_branch_delta_encoded_len,
    WorthQueryArchiveBranchDelta, WorthQueryArchiveCommit, WorthQueryArchiveCommitOrigin,
    WorthQueryArchiveContent, WorthQueryArchiveFrontier,
};

use crate::{
    binary_input::BinaryInput,
    binary_output::BinaryOutput,
    denial::{
        WorthQueryPackageArchiveDenial as Denial, WorthQueryPackageArchiveDenialKind as Kind,
    },
    limits::WorthQueryPackageArchiveLimits,
};

const MAGIC: &[u8; 8] = b"WQREVW01";
const VERSION: u16 = 1;
const DIGEST_BYTES: usize = 32;
const FRAME_BYTES: usize = MAGIC.len() + 2 + DIGEST_BYTES * 3 + 4 * 2;

/// The content carried in a review archive. Lengths and the entire frame are
/// bounded by the package-archive policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryReviewArchiveSections<'a> {
    pub program_epoch: [u8; DIGEST_BYTES],
    pub review_packet: &'a [u8],
    pub branch_delta: &'a [u8],
}

/// An intact archive as read from an untrusted medium.
#[derive(Debug)]
pub struct WorthQueryUntrustedReviewArchive<'a> {
    sections: WorthQueryReviewArchiveSections<'a>,
    packet_digest: [u8; DIGEST_BYTES],
    archive_digest: [u8; DIGEST_BYTES],
}

impl<'a> WorthQueryUntrustedReviewArchive<'a> {
    pub const fn sections(&self) -> WorthQueryReviewArchiveSections<'a> {
        self.sections
    }

    pub const fn packet_digest(&self) -> &[u8; DIGEST_BYTES] {
        &self.packet_digest
    }

    /// The frame's content address. A receiver must compare this with an
    /// independently trusted address or authenticate its source separately.
    pub const fn archive_digest(&self) -> &[u8; DIGEST_BYTES] {
        &self.archive_digest
    }
}

/// Receiver expectations. The archive and packet digests come from source trust
/// policy, and the epoch comes from the receiving program.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryReviewArchiveExpectations {
    pub archive_digest: [u8; DIGEST_BYTES],
    pub packet_digest: [u8; DIGEST_BYTES],
    pub program_epoch: [u8; DIGEST_BYTES],
}

/// Bind an intact archive to independently authenticated expectations. This
/// still supplies only descriptive input to the target Home's admission.
///
/// The archive identity covers the epoch and the delta as well as the packet.
/// The caller must obtain it through source trust policy, outside the archive.
pub fn verify_review_archive(
    archive: &WorthQueryUntrustedReviewArchive<'_>,
    expected: &WorthQueryReviewArchiveExpectations,
) -> Result<(), Denial> {
    let digest_matches = archive.packet_digest() == &expected.packet_digest;
    let epoch_matches = archive.sections().program_epoch == expected.program_epoch;
    if !verify_packet_digest_and_epoch(digest_matches, epoch_matches) {
        let kind = if digest_matches {
            Kind::ReviewProgramEpochMismatch
        } else {
            Kind::ReviewPacketDigestMismatch
        };
        return Err(Denial::new(kind));
    }
    if archive.archive_digest() != &expected.archive_digest {
        return Err(Denial::new(Kind::ReviewArchiveIdentityMismatch));
    }
    Ok(())
}

/// The packet and delta bound to the receiving program and an independently
/// authenticated address. The receiving Home still admits the branch data.
#[derive(Debug)]
pub struct WorthQueryAuthenticatedReviewArchive<'a> {
    archive: WorthQueryUntrustedReviewArchive<'a>,
}

impl<'a> WorthQueryAuthenticatedReviewArchive<'a> {
    pub const fn sections(&self) -> WorthQueryReviewArchiveSections<'a> {
        self.archive.sections()
    }
}

/// Refuse an archive whose content address is not the one the receiver learned
/// from a source it trusts. The address covers the packet, the epoch and the
/// delta, so nothing of an archive is read before this holds.
pub fn require_review_archive_address(
    archive: &WorthQueryUntrustedReviewArchive<'_>,
    authenticated_digest: [u8; DIGEST_BYTES],
) -> Result<(), Denial> {
    match archive.archive_digest() == &authenticated_digest {
        true => Ok(()),
        false => Err(Denial::new(Kind::ReviewArchiveIdentityMismatch)),
    }
}

/// Admit the transport for a receiving program. Decoding verified the packet
/// checksum; the authenticated archive address binds those exact packet bytes
/// with the delta, and the epoch must be the one the receiver installs.
pub fn admit_review_archive(
    archive: WorthQueryUntrustedReviewArchive<'_>,
    authenticated_digest: [u8; DIGEST_BYTES],
    installed_epoch: [u8; DIGEST_BYTES],
) -> Result<WorthQueryAuthenticatedReviewArchive<'_>, Denial> {
    let address_matches = archive.archive_digest() == &authenticated_digest;
    let epoch_matches = archive.sections().program_epoch == installed_epoch;
    if !verify_packet_digest_and_epoch(address_matches, epoch_matches) {
        let kind = match address_matches {
            true => Kind::ReviewProgramEpochMismatch,
            false => Kind::ReviewArchiveIdentityMismatch,
        };
        return Err(Denial::new(kind));
    }
    Ok(WorthQueryAuthenticatedReviewArchive { archive })
}

/// Encode the canonical packet bytes and retained branch delta together.
/// Complexity: O(encoded bytes).
pub fn encode_review_archive(
    sections: WorthQueryReviewArchiveSections<'_>,
    limits: WorthQueryPackageArchiveLimits,
) -> Result<Vec<u8>, Denial> {
    let size_denial = || Denial::new(Kind::ArchiveByteBudgetExceeded);
    let packet_length = u32::try_from(sections.review_packet.len()).map_err(|_| size_denial())?;
    let delta_length = u32::try_from(sections.branch_delta.len()).map_err(|_| size_denial())?;
    let capacity =
        review_archive_encoded_len(packet_length as usize, delta_length as usize, limits)?;

    let mut out = BinaryOutput::with_capacity(capacity);
    out.raw_bytes(MAGIC);
    out.u16(VERSION);
    out.raw_bytes(&sections.program_epoch);
    out.raw_bytes(&Sha256::digest(sections.review_packet));
    out.u32(packet_length);
    out.u32(delta_length);
    out.raw_bytes(sections.review_packet);
    out.raw_bytes(sections.branch_delta);
    let mut bytes = out.into_bytes();
    let checksum = Sha256::digest(&bytes);
    bytes.extend_from_slice(&checksum);
    Ok(bytes)
}

/// Exact transport backing required by the encoder.
pub fn review_archive_encoded_len(
    packet: usize,
    delta: usize,
    limits: WorthQueryPackageArchiveLimits,
) -> Result<usize, Denial> {
    let packet = u32::try_from(packet).map_err(|_| Denial::new(Kind::ArchiveByteBudgetExceeded))?;
    let delta = u32::try_from(delta).map_err(|_| Denial::new(Kind::ArchiveByteBudgetExceeded))?;
    bounded_frame_length(u64::from(packet) + u64::from(delta), limits)
}

/// The content address an encoded archive ends with.
pub fn review_archive_address(encoded: &[u8]) -> Option<[u8; DIGEST_BYTES]> {
    encoded.last_chunk().copied()
}

/// Bound temporary decoder tables before materializing either section.
///
/// The packet keeps compact base and resolution arrays. In the delta, the
/// smallest entry is a four-byte body length, which can expand to a two-word
/// slice and a doubling allocation. Fixed frontier/commit/content entries
/// have larger wire minima and fit this allowance including the closure map.
pub fn review_archive_decode_backing(
    sections: WorthQueryReviewArchiveSections<'_>,
    limits: WorthQueryPackageArchiveLimits,
) -> Result<u64, Denial> {
    review_archive_encoded_len(
        sections.review_packet.len(),
        sections.branch_delta.len(),
        limits,
    )?;
    let packet = sections.review_packet.len() as u64;
    let delta = sections.branch_delta.len() as u64;
    let pointer_bytes = std::mem::size_of::<&[u8]>() as u64;
    Ok(2 * packet + (2 * pointer_bytes / 4) * delta)
}

/// Verify the frame without allocating or interpreting its review or delta.
/// Complexity: O(encoded bytes) on intact frames. Lengths are checked before
/// either digest is calculated.
pub fn decode_review_archive(
    bytes: &[u8],
    limits: WorthQueryPackageArchiveLimits,
) -> Result<WorthQueryUntrustedReviewArchive<'_>, Denial> {
    let mut input = BinaryInput::new(bytes);
    if input.take(MAGIC.len())? != MAGIC {
        return Err(Denial::new(Kind::InvalidMagic));
    }
    if input.u16()? != VERSION {
        return Err(Denial::new(Kind::UnsupportedArchiveVersion));
    }
    let program_epoch = input.array()?;
    let packet_digest = input.array()?;
    let packet_length = input.u32()?;
    let delta_length = input.u32()?;
    bounded_frame_length(u64::from(packet_length) + u64::from(delta_length), limits)?;

    let review_packet = input.take(packet_length as usize)?;
    let branch_delta = input.take(delta_length as usize)?;
    let archive_digest = input.array()?;
    if !input.is_finished() {
        return Err(Denial::new(Kind::TrailingBytes));
    }
    if digest(review_packet) != packet_digest {
        return Err(Denial::new(Kind::ReviewPacketDigestMismatch));
    }
    if digest(&bytes[..bytes.len() - DIGEST_BYTES]) != archive_digest {
        return Err(Denial::new(Kind::ArchiveChecksumMismatch));
    }
    Ok(WorthQueryUntrustedReviewArchive {
        sections: WorthQueryReviewArchiveSections {
            program_epoch,
            review_packet,
            branch_delta,
        },
        packet_digest,
        archive_digest,
    })
}

fn bounded_frame_length(
    payload: u64,
    limits: WorthQueryPackageArchiveLimits,
) -> Result<usize, Denial> {
    let limits = limits.narrowed();
    let length = payload + FRAME_BYTES as u64;
    if length > limits.maximum_archive_bytes() {
        return Err(Denial::new(Kind::ArchiveByteBudgetExceeded));
    }
    if payload > limits.maximum_logical_bytes() {
        return Err(Denial::new(Kind::LogicalByteBudgetExceeded));
    }
    usize::try_from(length).map_err(|_| Denial::new(Kind::ArchiveByteBudgetExceeded))
}

fn digest(bytes: &[u8]) -> [u8; DIGEST_BYTES] {
    Sha256::digest(bytes).into()
}
