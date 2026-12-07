use worth_store_physical_backend::ArtifactTreeMedia;

use super::{
    interrupted_active_tail::{InterruptedActiveSegment, InterruptedActiveTail},
    trailing_empty_segment::TrailingEmptySegment,
    PhysicalWalOpenFailure, WalReplay,
};

pub(super) fn apply(
    tree: &ArtifactTreeMedia<'_>,
    recovery: Option<&mut WalReplay>,
    tail: Option<InterruptedActiveTail>,
    segment: Option<InterruptedActiveSegment>,
    empty: Option<TrailingEmptySegment>,
) -> Result<(), PhysicalWalOpenFailure> {
    let repairs = tail
        .into_iter()
        .map(InterruptedActiveTail::repair)
        .chain(segment.into_iter().map(InterruptedActiveSegment::repair))
        .chain(empty.into_iter().map(TrailingEmptySegment::repair));
    if let Some(recovery) = recovery {
        recovery.repairs.extend(repairs);
    } else {
        for repair in repairs {
            repair.apply(tree)?;
        }
    }
    Ok(())
}
