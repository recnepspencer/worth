use sha2::{Digest, Sha256};
use worth_proof::CanonicalVec;
use worth_store_physical_format::{encode_data_frame_page_lsn, DurableFrameKind, PhysicalPageLsn};
use worth_store_wal::LogSequenceNumber;

use super::{CertifiedPriorPageBasis, PhysicalDataFrameIdentity};

#[cfg(test)]
#[path = "page_wal_basis/causal_extension_tests.rs"]
mod causal_extension_tests;
#[cfg(test)]
#[path = "page_wal_basis/stamp_proof_tests.rs"]
mod stamp_proof_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PhysicalRedoLsn {
    ordinal: u32,
    lsn: LogSequenceNumber,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PhysicalRedoTargetClaim {
    target: PhysicalDataFrameIdentity,
    resulting_payload_digest: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageWalBasis {
    target: PhysicalDataFrameIdentity,
    prior: CertifiedPriorPageBasis,
    delta: CanonicalVec<PhysicalRedoLsn>,
    resulting_page_lsn: PhysicalPageLsn,
    resulting_payload_digest: [u8; 32],
}

impl PhysicalRedoLsn {
    pub(in crate::physical_runtime) const fn new(ordinal: u32, lsn: LogSequenceNumber) -> Self {
        Self { ordinal, lsn }
    }

    pub const fn ordinal(self) -> u32 {
        self.ordinal
    }

    pub const fn lsn(self) -> LogSequenceNumber {
        self.lsn
    }
}

impl PhysicalRedoTargetClaim {
    pub(in crate::physical_runtime) const fn new(
        target: PhysicalDataFrameIdentity,
        resulting_payload_digest: [u8; 32],
    ) -> Self {
        Self {
            target,
            resulting_payload_digest,
        }
    }

    pub const fn target(self) -> PhysicalDataFrameIdentity {
        self.target
    }

    pub const fn resulting_payload_digest(self) -> [u8; 32] {
        self.resulting_payload_digest
    }
}

/// Why a frame could not be stamped with its WAL basis. Either way the frame
/// bytes are unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum PageWalStampDenial {
    /// The delta is not a strict causal extension of the certified prior, or
    /// the prior does not certify this target.
    NotCausalExtension,
    /// The submitted bytes are not a valid durable data frame of the
    /// target's kind; the stamp verified them and refused.
    InvalidFrame,
}

impl PageWalBasis {
    /// Stamps `frame` with the page LSN its delta reaches and returns that
    /// basis. The basis is decided before the bytes change; the stamp
    /// verifies the submitted frame (framing and CRC32C) and reseals it, and
    /// a successful stamp is the proof that the frame now decodes to exactly
    /// `resulting_page_lsn`, so the stamped bytes are never decoded again.
    pub(in crate::physical_runtime) fn stamp_frame(
        target: PhysicalDataFrameIdentity,
        prior: CertifiedPriorPageBasis,
        delta: CanonicalVec<PhysicalRedoLsn>,
        frame: &mut [u8],
    ) -> Result<Self, PageWalStampDenial> {
        if !prior.admits_target(target) {
            return Err(PageWalStampDenial::NotCausalExtension);
        }
        let resulting = strictly_advancing_result(prior.page_lsn(), delta.as_slice())
            .ok_or(PageWalStampDenial::NotCausalExtension)?;
        let resulting_page_lsn = PhysicalPageLsn::new(resulting.get());
        encode_data_frame_page_lsn(frame, durable_kind(target.kind()), resulting_page_lsn)
            .map_err(|_| PageWalStampDenial::InvalidFrame)?;
        Ok(Self {
            target,
            prior,
            delta,
            resulting_page_lsn,
            resulting_payload_digest: Sha256::digest(&*frame).into(),
        })
    }

    pub const fn target(&self) -> PhysicalDataFrameIdentity {
        self.target
    }

    pub const fn prior(&self) -> CertifiedPriorPageBasis {
        self.prior
    }

    pub fn delta(&self) -> &[PhysicalRedoLsn] {
        self.delta.as_slice()
    }

    pub const fn resulting_page_lsn(&self) -> PhysicalPageLsn {
        self.resulting_page_lsn
    }

    pub const fn resulting_payload_digest(&self) -> [u8; 32] {
        self.resulting_payload_digest
    }
}

const fn durable_kind(kind: super::PhysicalDataFrameKind) -> DurableFrameKind {
    match kind {
        super::PhysicalDataFrameKind::InlinePage => DurableFrameKind::InlinePage,
        super::PhysicalDataFrameKind::ExtentChunk => DurableFrameKind::Extent,
    }
}

fn strictly_advancing_result(
    prior: PhysicalPageLsn,
    delta: &[PhysicalRedoLsn],
) -> Option<LogSequenceNumber> {
    let mut previous = prior.get();
    for redo in delta {
        let current = redo.lsn().get();
        if current <= previous {
            return None;
        }
        previous = current;
    }
    delta.last().map(|redo| redo.lsn())
}
