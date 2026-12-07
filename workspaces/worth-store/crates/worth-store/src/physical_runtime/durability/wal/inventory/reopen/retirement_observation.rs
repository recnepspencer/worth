//! One WAL pass retains the native retirement intent and its exact interval.

use std::collections::BTreeMap;
use worth_store_physical_backend::ArtifactTreeFile;
use worth_store_physical_format::wal::{VerifiedWalFramePayload, WalSegmentArtifactIdentity};

use super::super::RetainedMaintenanceIntent;
use super::{PhysicalWalBindingReopenCutoff, PhysicalWalOpenFailure};
use crate::physical_runtime::durability::{RetirementRecord, RetirementReleaseProjection};

#[derive(Default)]
pub(super) struct RetirementObservations {
    pub(super) records: Vec<RetirementRecord>,
    pub(super) locations: Vec<(u64, u64)>,
    pub(super) maintenance: Vec<RetainedMaintenanceIntent>,
    pub(super) metadata: BTreeMap<u64, (RetirementReleaseProjection, Option<(u64, u64)>)>,
}

impl RetirementObservations {
    pub(super) fn observe(
        &mut self,
        frame: VerifiedWalFramePayload<'_>,
        identity: WalSegmentArtifactIdentity,
        artifact: &ArtifactTreeFile,
        offset: u64,
        cutoff: PhysicalWalBindingReopenCutoff,
        retirement_spans: &mut Vec<(u64, u64)>,
    ) -> Result<(), PhysicalWalOpenFailure> {
        let Some(record) =
            crate::physical_runtime::durability::retention::decode_retirement(frame.payload())
        else {
            return Err(PhysicalWalOpenFailure::MemberPayloadRejected);
        };
        if let Some(release) = record.release {
            let entry = self
                .metadata
                .entry(release.candidate_generation())
                .or_insert((release, None));
            if entry.0 != release {
                return Err(PhysicalWalOpenFailure::MemberPayloadRejected);
            }
            if !record.completion && entry.1.is_none() {
                entry.1 = Some((identity.segment().get(), identity.generation().get()));
            }
        }
        self.records.push(record);
        if let Some(intent) = RetainedMaintenanceIntent::from_verified(
            artifact.clone(),
            identity.segment().get(),
            identity.generation().get(),
            offset,
            frame,
        ) {
            self.maintenance.push(intent);
        }
        self.locations.push((
            frame.lsn_range().start().get(),
            frame.lsn_range().end_exclusive().get(),
        ));
        let range = frame.lsn_range();
        match cutoff.lsn() {
            Some(cutoff_lsn) if range.end_exclusive() <= cutoff_lsn => {}
            Some(cutoff_lsn) if range.start() < cutoff_lsn => {
                return Err(PhysicalWalOpenFailure::MemberPayloadRejected);
            }
            _ => retirement_spans.push((range.start().get(), range.end_exclusive().get())),
        }
        return Ok(());
    }
}
