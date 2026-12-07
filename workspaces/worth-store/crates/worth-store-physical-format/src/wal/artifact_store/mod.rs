mod exact_frontier_prefix;
mod integrity_scope_adapter;
mod inventory;
mod offline_segment_verification;
mod prefix_scan;
mod scan;
mod segment_inventory;

#[cfg(test)]
mod offline_segment_verification_tests;

use std::path::{Path, PathBuf};

use crate::wal_frame::{EncodedWalFrameV1, WalFrameV1Assembly, WalFrameV1Coordinates};

pub use exact_frontier_prefix::{
    inspect_wal_exact_frontier_prefix, WalExactFrontierPrefix, WalExactFrontierPrefixDenial,
    WalExactFrontierPrefixRequest,
};
pub use integrity_scope_adapter::wal_frame_integrity_scope_identity;
pub use inventory::{
    WalArtifactInventory, WalArtifactInventoryIdentity, WalArtifactInventoryScan,
    WalArtifactObservation, WalArtifactObservationRead, WalArtifactScanCounters,
};
pub use offline_segment_verification::{
    verify_bounded_wal_segment, verify_bounded_wal_segment_from_reader, BoundedWalSegmentDenial,
    BoundedWalSegmentObservation, BoundedWalSegmentVerificationRequest,
};
pub use segment_inventory::{
    inspect_bounded_wal_active_tail_with_evidence, inspect_complete_wal_segment,
    inspect_interrupted_wal_segment_start, inspect_verified_wal_active_tail,
    inspect_verified_wal_segment, InterruptedWalSegmentStart, InterruptedWalTail,
    VerifiedWalActiveTail, VerifiedWalArtifact, VerifiedWalFrame, VerifiedWalFramePayload,
    VerifiedWalSegment, WalActiveTailInspectionDenial, WalActiveTailInspectionFailure,
    WalSegmentArtifactIdentity, WalSegmentInspection,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalArtifactStoreDenial {
    InvalidArtifactPath,
    StoreBindingMismatch,
    InvalidFrame,
    /// A retired pre-consolidation WAL envelope (Law 21): refused unread.
    UnsupportedStoreFormatVersion {
        found: u16,
        supported: u16,
    },
    DigestMismatch,
    NonContiguousLsn,
    ArtifactReadBudgetExceeded {
        bytes: u64,
        maximum: u64,
    },
    Io,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalFrameAppendPlan {
    frame: EncodedWalFrameV1,
    valid_prefix_bytes: u64,
    observed_file_bytes: u64,
    prefix_bytes_scanned: u64,
}

pub fn prepare_wal_frame_append(
    root: &Path,
    segment_id: u64,
    generation: u64,
    lsn_start: u64,
    lsn_end: u64,
    declared_digest: &str,
    payload: &[u8],
) -> Result<WalFrameAppendPlan, WalArtifactStoreDenial> {
    let prefix = prefix_scan::scan_segment_path(root, segment_id, generation)?;
    encode_append(
        segment_id,
        generation,
        lsn_start,
        lsn_end,
        declared_digest,
        payload,
        prefix,
    )
}

/// Seals a frame assembled in the writer's buffer at an already-observed
/// frontier, then shares its bytes.
pub(crate) fn seal_wal_frame_at_frontier(
    coordinates: [u64; 4],
    declared_digest: &str,
    assembly: WalFrameV1Assembly<'_>,
    valid_prefix_bytes: u64,
    last_lsn_end: Option<u64>,
) -> Result<WalFrameAppendPlan, WalArtifactStoreDenial> {
    let [segment_id, generation, lsn_start, lsn_end] = coordinates;
    if last_lsn_end.is_some_and(|last| last != lsn_start) {
        return Err(WalArtifactStoreDenial::NonContiguousLsn);
    }
    let coordinates = WalFrameV1Coordinates::new(segment_id, generation, lsn_start, lsn_end)
        .map_err(map_wal_frame_denial)?;
    let sealed = assembly
        .seal(coordinates, declared_digest.as_bytes())
        .map_err(map_wal_frame_denial)?;
    Ok(WalFrameAppendPlan {
        frame: sealed.share(),
        valid_prefix_bytes,
        observed_file_bytes: valid_prefix_bytes,
        prefix_bytes_scanned: 0,
    })
}

pub(crate) fn encode_wal_frame_at_frontier(
    segment_id: u64,
    generation: u64,
    lsn_start: u64,
    lsn_end: u64,
    declared_digest: &str,
    payload: &[u8],
    valid_prefix_bytes: u64,
    last_lsn_end: Option<u64>,
) -> Result<WalFrameAppendPlan, WalArtifactStoreDenial> {
    encode_append(
        segment_id,
        generation,
        lsn_start,
        lsn_end,
        declared_digest,
        payload,
        prefix_scan::WalPrefixScan {
            valid_prefix_bytes,
            observed_file_bytes: valid_prefix_bytes,
            last_lsn_end,
            bytes_scanned: 0,
        },
    )
}

fn encode_append(
    segment_id: u64,
    generation: u64,
    lsn_start: u64,
    lsn_end: u64,
    declared_digest: &str,
    payload: &[u8],
    prefix: prefix_scan::WalPrefixScan,
) -> Result<WalFrameAppendPlan, WalArtifactStoreDenial> {
    if prefix.last_lsn_end.is_some_and(|last| last != lsn_start) {
        return Err(WalArtifactStoreDenial::NonContiguousLsn);
    }
    let request = crate::wal_frame::WalFrameV1EncodeRequest::new(
        segment_id,
        generation,
        lsn_start,
        lsn_end,
        declared_digest.as_bytes(),
        payload,
    )
    .map_err(map_wal_frame_denial)?;
    Ok(WalFrameAppendPlan {
        frame: crate::wal_frame::encode_admitted_wal_frame_v1(request),
        valid_prefix_bytes: prefix.valid_prefix_bytes,
        observed_file_bytes: prefix.observed_file_bytes,
        prefix_bytes_scanned: prefix.bytes_scanned,
    })
}

fn map_wal_frame_denial(denial: crate::wal_frame::WalFrameV1Denial) -> WalArtifactStoreDenial {
    use crate::wal_frame::WalFrameV1Denial;

    match denial {
        WalFrameV1Denial::ChecksumMismatch => WalArtifactStoreDenial::DigestMismatch,
        WalFrameV1Denial::UnsupportedStoreFormatVersion { found, supported } => {
            WalArtifactStoreDenial::UnsupportedStoreFormatVersion { found, supported }
        }
        WalFrameV1Denial::WrongMagic
        | WalFrameV1Denial::UnsupportedVersion(_)
        | WalFrameV1Denial::HeaderLengthMismatch(_)
        | WalFrameV1Denial::InvalidSegmentIdentity
        | WalFrameV1Denial::InvalidGeneration
        | WalFrameV1Denial::InvalidLsnRange
        | WalFrameV1Denial::EmptyPayload
        | WalFrameV1Denial::PayloadLengthMismatch => WalArtifactStoreDenial::InvalidFrame,
    }
}

impl WalFrameAppendPlan {
    /// Renders the segment artifact path the frame's header names.
    pub fn relative_path(&self) -> PathBuf {
        let header = self.frame.header();
        segment_inventory::wal_segment_relative_path(header.segment_id(), header.generation())
            .expect("an encoded frame header names a nonzero segment and generation")
    }

    pub fn encoded_frame(&self) -> &[u8] {
        self.frame.bytes()
    }

    /// The sealed frame: `encoded_frame` with the header and frame digest
    /// its encoder established. A clone shares the one frame allocation, so
    /// the effect that writes the frame neither copies nor rehashes it.
    pub const fn sealed_frame(&self) -> &EncodedWalFrameV1 {
        &self.frame
    }

    /// The header the encoder wrote into `encoded_frame`.
    pub const fn admitted_header(&self) -> crate::wal_frame::WalFrameV1Header {
        self.frame.header()
    }

    /// The frame's identity (`WalFrameV1Header::frame_digest`), established
    /// while sealing it.
    pub const fn frame_digest(&self) -> [u8; 32] {
        self.frame.frame_digest()
    }

    pub const fn valid_prefix_bytes(&self) -> u64 {
        self.valid_prefix_bytes
    }

    pub const fn observed_file_bytes(&self) -> u64 {
        self.observed_file_bytes
    }

    /// Bytes read while establishing the pre-append durable prefix.
    /// A reused reconstructive planner reports only newly observed suffix bytes.
    pub const fn prefix_bytes_scanned(&self) -> u64 {
        self.prefix_bytes_scanned
    }
}
