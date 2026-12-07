//! Resume a durable native retirement, then offer newly dropped blob extents
//! to the ordinary retention owner under its checkpoint and reach rules.

use crate::physical_runtime::{PhysicalRetirementDenial as Denial, ServingPhysicalRuntime};

use super::{RecoveryFailureKind, RecoveryMediaReason, RecoveryReportEnvelope};

pub(super) fn settle(
    runtime: &ServingPhysicalRuntime,
    replayed_drops: usize,
    report: &mut RecoveryReportEnvelope,
) -> Result<bool, RecoveryFailureKind> {
    let director = runtime.recovery_publication();
    let pending = director.has_pending_extent_release();
    let mut settled = false;
    for attempt in 0..replayed_drops.saturating_add(usize::from(pending)) {
        match runtime.retire_displaced_artifact() {
            Ok(Some(completed)) => {
                settled = true;
                report.discarded_orphan_files += completed.artifact.files().len() as u64;
            }
            Ok(None) => {}
            Err(
                Denial::Absent | Denial::Protected | Denial::Retained | Denial::ArenaIndexCapacity,
            ) if !pending || attempt != 0 => {
                break;
            }
            Err(denial) => {
                return Err(RecoveryFailureKind::MediaIoError {
                    op: "resume blob retirement",
                    reason: RecoveryMediaReason::Retirement(denial),
                })
            }
        }
    }
    Ok(settled)
}
