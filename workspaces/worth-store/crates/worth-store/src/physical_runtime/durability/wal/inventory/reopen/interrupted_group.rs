use sha2::{Digest, Sha256};
use worth_store_physical_backend::ArtifactTreeFile;
use worth_store_physical_format::wal::{
    WalLsnRange, WalSegmentInspection, WalTopologyDenialKind as Topology, WAL_ORIGIN,
};

use super::super::publication_roster::InterruptedPublicationGroup;
use super::{PhysicalWalOpenFailure, ReopenedPhysicalWalMember, WalReplay};
use crate::physical_runtime::recovery::replay_wal::WalRepair;

pub(super) fn discard_suffix(
    replay: &mut WalReplay,
    retained: &mut Vec<ReopenedPhysicalWalMember>,
    artifact: &ArtifactTreeFile,
    bytes: &[u8],
    inspection: WalSegmentInspection,
    previous: Option<&WalSegmentInspection>,
    group: InterruptedPublicationGroup,
) -> Result<Option<WalSegmentInspection>, PhysicalWalOpenFailure> {
    let retain_bytes = inspection.byte_count() - group.bytes;
    if retain_bytes == 0 {
        require_discardable_segment(&inspection, previous)?;
        if previous.is_none() {
            super::empty::require_unpublished_origin(Some(replay))?;
        }
    }
    retained.retain(|member| member.lsn_range().start() < group.start);
    replay
        .members
        .retain(|member| member.binding.member().lsn_range().start() < group.start);
    if retain_bytes == 0 {
        replay.repairs.push(WalRepair::Remove(artifact.clone()));
        return Ok(None);
    }
    let range = WalLsnRange::new(inspection.lsn_range().start(), group.start)
        .map_err(|_| PhysicalWalOpenFailure::IncompletePublicationGroup)?;
    let inspection = WalSegmentInspection::from_admitted_frames(
        inspection.identity(),
        range,
        inspection.frame_count() - group.members as u64,
        retain_bytes,
        Sha256::digest(&bytes[..retain_bytes as usize]).into(),
    )
    .ok_or(PhysicalWalOpenFailure::IncompletePublicationGroup)?;
    replay.repairs.push(WalRepair::Truncate {
        file: artifact.clone(),
        retain_bytes,
    });
    Ok(Some(inspection))
}

fn require_discardable_segment(
    active: &WalSegmentInspection,
    previous: Option<&WalSegmentInspection>,
) -> Result<(), PhysicalWalOpenFailure> {
    let (expected_generation, expected_segment, expected_lsn) = match previous {
        Some(previous) => (
            previous.identity().generation(),
            previous.identity().segment().get().checked_add(1),
            previous.lsn_range().end_exclusive(),
        ),
        None => (
            WAL_ORIGIN.generation(),
            Some(WAL_ORIGIN.segment().get()),
            WAL_ORIGIN.lsn(),
        ),
    };
    let identity = active.identity();
    let start = active.lsn_range().start();
    if identity.generation() != expected_generation {
        return Err(PhysicalWalOpenFailure::Topology(Topology::WrongGeneration));
    }
    if Some(identity.segment().get()) != expected_segment {
        return Err(PhysicalWalOpenFailure::Topology(
            Topology::NonContiguousSegment,
        ));
    }
    if start != expected_lsn {
        return Err(PhysicalWalOpenFailure::Topology(Topology::Gap));
    }
    Ok(())
}
