//! Data frames (inline pages and extent chunks) between their encoder and
//! their one seal.
//!
//! An encoder builds the frame unsealed, recording the subject and format it
//! wrote, so nothing re-reads the bytes to learn them. The frame is sealed
//! once, after its final page LSN is written; a seal that its WAL binding
//! later abandons returns to the unsealed form without another pass.
use std::sync::Arc;

use super::durable_frame::{seal_data_frame_at, unseal_data_frame_at};
use crate::{
    PersistedPhysicalDataFrameSubject, PhysicalPageLsn, PhysicalRecordFormatDeclaration,
    DURABLE_FRAME_HEADER_BYTES,
};

/// A data frame whose header is final but for its page LSN and seal. Only
/// this crate's encoders build one, so its subject, format and page LSN are
/// the ones its bytes declare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsealedDataFrame {
    subject: PersistedPhysicalDataFrameSubject,
    format: PhysicalRecordFormatDeclaration,
    page_lsn: PhysicalPageLsn,
    bytes: Vec<u8>,
}

/// A data frame sealed at its final page LSN, held as one shared allocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedDataFrame {
    subject: PersistedPhysicalDataFrameSubject,
    format: PhysicalRecordFormatDeclaration,
    page_lsn: PhysicalPageLsn,
    bytes: Arc<Vec<u8>>,
}

impl UnsealedDataFrame {
    /// `bytes` is a frame this crate's encoder filled, with a zero seal field.
    pub(crate) fn from_encoder(
        subject: PersistedPhysicalDataFrameSubject,
        format: PhysicalRecordFormatDeclaration,
        page_lsn: PhysicalPageLsn,
        bytes: Vec<u8>,
    ) -> Self {
        debug_assert!(bytes.len() >= DURABLE_FRAME_HEADER_BYTES);
        Self {
            subject,
            format,
            page_lsn,
            bytes,
        }
    }

    pub const fn subject(&self) -> PersistedPhysicalDataFrameSubject {
        self.subject
    }

    pub const fn format(&self) -> PhysicalRecordFormatDeclaration {
        self.format
    }

    /// The page LSN the frame carries until it is sealed.
    pub const fn page_lsn(&self) -> PhysicalPageLsn {
        self.page_lsn
    }

    /// The complete frame length once sealed.
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Writes `page_lsn` and seals the frame in its one checksum pass.
    pub fn seal(mut self, page_lsn: PhysicalPageLsn) -> SealedDataFrame {
        seal_data_frame_at(&mut self.bytes, page_lsn);
        SealedDataFrame {
            subject: self.subject,
            format: self.format,
            page_lsn,
            bytes: Arc::new(self.bytes),
        }
    }
}

impl SealedDataFrame {
    pub const fn subject(&self) -> PersistedPhysicalDataFrameSubject {
        self.subject
    }

    pub const fn format(&self) -> PhysicalRecordFormatDeclaration {
        self.format
    }

    /// The page LSN the sealed bytes decode to.
    pub const fn page_lsn(&self) -> PhysicalPageLsn {
        self.page_lsn
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The sealed bytes as one shared allocation, for read-only projections.
    pub fn shared_bytes(&self) -> Arc<Vec<u8>> {
        Arc::clone(&self.bytes)
    }

    pub fn into_bytes(self) -> Vec<u8> {
        Arc::unwrap_or_clone(self.bytes)
    }

    /// Abandons the seal and restores the unsealed frame at `page_lsn`.
    pub fn unseal(self, page_lsn: PhysicalPageLsn) -> UnsealedDataFrame {
        let mut bytes = Arc::unwrap_or_clone(self.bytes);
        unseal_data_frame_at(&mut bytes, page_lsn);
        UnsealedDataFrame {
            subject: self.subject,
            format: self.format,
            page_lsn,
            bytes,
        }
    }
}
