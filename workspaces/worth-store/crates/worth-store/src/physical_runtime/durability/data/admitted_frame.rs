use std::sync::Arc;

use worth_store_physical_format::{
    PhysicalPageLsn, PhysicalRecordFormatDeclaration, SealedDataFrame, UnsealedDataFrame,
};

use super::PhysicalDataFrameIdentity;

/// An unsealed data frame admitted for `target`: the format encoder that built
/// it recorded the subject, format and page LSN its bytes declare, and those
/// are the target's. Admission reads no frame byte; the frame is sealed once,
/// by its WAL binding, at the page LSN that binding reaches.
pub(in crate::physical_runtime) struct AdmittedDataFrame {
    target: PhysicalDataFrameIdentity,
    frame: UnsealedDataFrame,
}

/// An admitted frame sealed at its WAL-bound page LSN. A recovery projection
/// may share the sealed allocation read-only.
pub(in crate::physical_runtime) struct BoundDataFrame {
    target: PhysicalDataFrameIdentity,
    frame: SealedDataFrame,
}

impl AdmittedDataFrame {
    /// Admits `frame` for `target`, or returns `None` when its encoder built
    /// it for another subject, format or length.
    pub(in crate::physical_runtime) fn admit(
        target: PhysicalDataFrameIdentity,
        format: PhysicalRecordFormatDeclaration,
        frame: UnsealedDataFrame,
    ) -> Option<Self> {
        target
            .admits_unsealed(format, &frame)
            .then_some(Self { target, frame })
    }

    pub(in crate::physical_runtime) const fn target(&self) -> PhysicalDataFrameIdentity {
        self.target
    }

    /// The page LSN the frame carries until it is sealed.
    pub(in crate::physical_runtime) const fn page_lsn(&self) -> PhysicalPageLsn {
        self.frame.page_lsn()
    }

    pub(in crate::physical_runtime) fn len(&self) -> usize {
        self.frame.len()
    }

    /// Seals the frame at `page_lsn` in its one checksum pass.
    pub(super) fn seal(self, page_lsn: PhysicalPageLsn) -> BoundDataFrame {
        BoundDataFrame {
            target: self.target,
            frame: self.frame.seal(page_lsn),
        }
    }
}

impl BoundDataFrame {
    pub(in crate::physical_runtime) fn bytes(&self) -> &[u8] {
        self.frame.bytes()
    }

    pub(in crate::physical_runtime) fn shared_bytes(&self) -> Arc<Vec<u8>> {
        self.frame.shared_bytes()
    }

    /// Abandons the seal, restoring the admitted frame at `page_lsn`, the
    /// page LSN it was admitted at.
    pub(super) fn unseal(self, page_lsn: PhysicalPageLsn) -> AdmittedDataFrame {
        AdmittedDataFrame {
            target: self.target,
            frame: self.frame.unseal(page_lsn),
        }
    }
}
