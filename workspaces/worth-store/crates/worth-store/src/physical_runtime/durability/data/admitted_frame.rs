use worth_store_physical_format::{
    restamp_data_frame_page_lsn, DurableFrameKind, PhysicalPageLsn, PhysicalRecordFormatDeclaration,
};

use super::{PhysicalDataFrameIdentity, PhysicalDataFrameKind};

/// Data frame bytes one verifying decode admitted for `target`: framing,
/// CRC32C, kind, format, length and the target's page or chunk identity.
/// The bytes are private and change only through `restamp`, which keeps a
/// verified frame verified, so they decode to exactly `page_lsn` for as long
/// as this value lives.
pub(in crate::physical_runtime) struct AdmittedDataFrame {
    target: PhysicalDataFrameIdentity,
    page_lsn: PhysicalPageLsn,
    bytes: Vec<u8>,
}

impl AdmittedDataFrame {
    /// Admits `bytes` with one decode, or returns `None` when they are not a
    /// verified data frame of `target` in `format`.
    pub(in crate::physical_runtime) fn admit(
        target: PhysicalDataFrameIdentity,
        format: PhysicalRecordFormatDeclaration,
        bytes: Vec<u8>,
    ) -> Option<Self> {
        let page_lsn = target.admits_bytes(format, &bytes)?;
        Some(Self {
            target,
            page_lsn,
            bytes,
        })
    }

    pub(in crate::physical_runtime) const fn target(&self) -> PhysicalDataFrameIdentity {
        self.target
    }

    /// The page LSN the bytes decode to.
    pub(in crate::physical_runtime) const fn page_lsn(&self) -> PhysicalPageLsn {
        self.page_lsn
    }

    pub(in crate::physical_runtime) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Writes `page_lsn` without reading the payload: the restamp carries the
    /// checksum by the field's own change, so the admitted frame stays
    /// verified and now decodes to `page_lsn`.
    pub(super) fn restamp(&mut self, page_lsn: PhysicalPageLsn) {
        restamp_data_frame_page_lsn(&mut self.bytes, durable_kind(self.target.kind()), page_lsn)
            .expect("an admitted frame has the envelope it was admitted with");
        self.page_lsn = page_lsn;
    }
}

const fn durable_kind(kind: PhysicalDataFrameKind) -> DurableFrameKind {
    match kind {
        PhysicalDataFrameKind::InlinePage => DurableFrameKind::InlinePage,
        PhysicalDataFrameKind::ExtentChunk => DurableFrameKind::Extent,
    }
}
