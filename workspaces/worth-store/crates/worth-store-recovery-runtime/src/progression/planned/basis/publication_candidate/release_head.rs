//! Reproduces the exact WAL-named COW metadata effect. No replay-time head
//! allocation or routed-control inference is allowed here.

use worth_store_physical_format::ReleaseCustodyHeadBlockReferenceV1;

use crate::progression::planned::basis::RecoveryBaseImagePlan;

pub(super) fn result_fields(
    base: &RecoveryBaseImagePlan,
) -> (Option<ReleaseCustodyHeadBlockReferenceV1>, u64) {
    match base.release_head_replay() {
        Some(replay) => (
            Some(replay.effect().result_root()),
            replay.effect().result_next_block(),
        ),
        None => (
            base.selected_root().release_custody_head_root(),
            base.selected_root().next_release_custody_head_block(),
        ),
    }
}
