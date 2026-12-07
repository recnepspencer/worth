use sha2::{Digest, Sha256};
use worth_store_physical_backend::ArtifactTreeFile;
use worth_store_physical_format::wal::{WalLsnRange, WalSegmentInspection};

use super::super::publication_roster::InterruptedPublicationGroup;
use super::{PhysicalWalOpenFailure, ReopenedPhysicalWalMember, WalReplay};
use crate::physical_runtime::recovery::replay_wal::WalRepair;

pub(super) fn discard_suffix(
    replay: &mut WalReplay,
    retained: &mut Vec<ReopenedPhysicalWalMember>,
    artifact: &ArtifactTreeFile,
    bytes: &[u8],
    inspection: WalSegmentInspection,
    group: InterruptedPublicationGroup,
) -> Result<Option<WalSegmentInspection>, PhysicalWalOpenFailure> {
    let retain_bytes = inspection.byte_count() - group.bytes;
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
