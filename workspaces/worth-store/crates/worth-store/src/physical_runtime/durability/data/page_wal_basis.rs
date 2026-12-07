use sha2::{Digest, Sha256};
use worth_proof::CanonicalVec;
use worth_store_physical_format::wal::LogSequenceNumber;
use worth_store_physical_format::PhysicalPageLsn;

use super::{AdmittedDataFrame, CertifiedPriorPageBasis, PhysicalDataFrameIdentity};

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

/// Why an admitted frame could not be stamped with its WAL basis: the delta
/// is not a strict causal extension of the certified prior, or the prior does
/// not certify this frame. The frame bytes are unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum PageWalStampDenial {
    NotCausalExtension,
}

impl PageWalBasis {
    /// Stamps the admitted `frame` with the page LSN its delta reaches and
    /// returns that basis. The basis is decided before the bytes change: the
    /// prior must certify the frame's target and the page LSN the frame was
    /// admitted at, and the delta must strictly advance it. The frame was
    /// verified when it was admitted, so the stamp is a restamp that reads no
    /// payload byte, and the stamped frame decodes to exactly
    /// `resulting_page_lsn` without being decoded again.
    pub(in crate::physical_runtime) fn stamp_frame(
        prior: CertifiedPriorPageBasis,
        delta: CanonicalVec<PhysicalRedoLsn>,
        frame: &mut AdmittedDataFrame,
    ) -> Result<Self, PageWalStampDenial> {
        let target = frame.target();
        if !prior.admits_target(target) || frame.page_lsn() != prior.page_lsn() {
            return Err(PageWalStampDenial::NotCausalExtension);
        }
        let resulting = strictly_advancing_result(prior.page_lsn(), delta.as_slice())
            .ok_or(PageWalStampDenial::NotCausalExtension)?;
        let resulting_page_lsn = PhysicalPageLsn::new(resulting.get());
        frame.restamp(resulting_page_lsn);
        Ok(Self {
            target,
            prior,
            delta,
            resulting_page_lsn,
            resulting_payload_digest: Sha256::digest(frame.bytes()).into(),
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
