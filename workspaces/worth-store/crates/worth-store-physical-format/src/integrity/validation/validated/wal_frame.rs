use std::ops::Range;

use crate::wal_frame::{BoundedWalFrameV1, WalFrameV1Header, WAL_FRAME_V1_HEADER_BYTES};
use crate::WalSegmentIdentity;

use super::super::{
    PhysicalArtifactScope, PhysicalIntegrityValidationDigest, PhysicalIntegrityValidationMechanism,
    PhysicalIntegrityValidationRecord, UntrustedPhysicalArtifact,
};

#[derive(Debug)]
pub struct IntegrityValidatedWalFrame<'media> {
    scope: PhysicalArtifactScope,
    header: WalFrameV1Header,
    payload_range: Range<usize>,
    validation_record: PhysicalIntegrityValidationRecord,
    inspected: UntrustedPhysicalArtifact<'media>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalPayloadProjectionDenial {
    InputIncarnationMismatch,
    SegmentIdentityMismatch,
}

#[derive(Debug)]
pub struct IntegrityValidatedWalPayloadProjection<'view, 'media> {
    validated: &'view IntegrityValidatedWalFrame<'media>,
}

impl<'media> IntegrityValidatedWalFrame<'media> {
    pub(crate) fn new(
        scope: PhysicalArtifactScope,
        decoded: BoundedWalFrameV1<'media>,
        inspected: UntrustedPhysicalArtifact<'media>,
    ) -> Option<Self> {
        let header = decoded.header();
        if !scope.is_wal_frame()
            || scope.wal_segment_identity()? != header.identity()
            || inspected.byte_count() != scope.byte_range().length()
        {
            return None;
        }
        let validation_record = PhysicalIntegrityValidationRecord::from_validated_scope(
            scope,
            PhysicalIntegrityValidationDigest::crc32c(scope.exact_wal_scope_digest()),
            PhysicalIntegrityValidationDigest::crc32c(header.seal()),
            PhysicalIntegrityValidationMechanism::Crc32cV1,
        )?;
        Some(Self {
            scope,
            header,
            payload_range: WAL_FRAME_V1_HEADER_BYTES
                ..WAL_FRAME_V1_HEADER_BYTES + decoded.payload().len(),
            validation_record,
            inspected,
        })
    }

    pub const fn scope(&self) -> PhysicalArtifactScope {
        self.scope
    }

    pub const fn segment_identity(&self) -> WalSegmentIdentity {
        match self.scope.wal_segment_identity() {
            Some(identity) => identity,
            None => unreachable!(),
        }
    }

    pub const fn lsn_start(&self) -> u64 {
        self.header.lsn_start()
    }

    pub const fn lsn_end(&self) -> u64 {
        self.header.lsn_end()
    }

    pub const fn identity_digest(&self) -> [u8; 32] {
        self.header.identity_digest()
    }

    /// The admitted frame's sealed header: coordinates, payload length and
    /// seal, from which its `frame_digest` identity is derived.
    pub const fn header(&self) -> WalFrameV1Header {
        self.header
    }

    pub fn project_payload<'view>(
        &'view self,
        input: UntrustedPhysicalArtifact<'media>,
        expected_segment: WalSegmentIdentity,
    ) -> Result<IntegrityValidatedWalPayloadProjection<'view, 'media>, WalPayloadProjectionDenial>
    {
        if !self.inspected.same_incarnation(input) {
            return Err(WalPayloadProjectionDenial::InputIncarnationMismatch);
        }
        if expected_segment != self.segment_identity() {
            return Err(WalPayloadProjectionDenial::SegmentIdentityMismatch);
        }
        Ok(IntegrityValidatedWalPayloadProjection { validated: self })
    }

    pub const fn into_validation_record(self) -> PhysicalIntegrityValidationRecord {
        self.validation_record
    }

    pub fn matches_input(&self, input: UntrustedPhysicalArtifact<'media>) -> bool {
        self.inspected.same_incarnation(input)
    }
}

impl IntegrityValidatedWalPayloadProjection<'_, '_> {
    pub const fn segment_identity(&self) -> WalSegmentIdentity {
        self.validated.segment_identity()
    }

    pub const fn lsn_start(&self) -> u64 {
        self.validated.lsn_start()
    }

    pub const fn lsn_end(&self) -> u64 {
        self.validated.lsn_end()
    }

    pub fn payload_range(&self) -> Range<usize> {
        self.validated.payload_range.clone()
    }
}
