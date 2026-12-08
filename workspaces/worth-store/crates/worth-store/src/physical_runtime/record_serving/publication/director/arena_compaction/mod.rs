pub(super) mod arena_evacuation;
pub(super) mod arena_evacuation_producer;
pub(super) mod artifact_scope;
pub(in crate::physical_runtime) mod extent_copy;
pub(super) mod extent_record_rewrite;
pub(super) mod rewrite_anchor;
pub(super) mod rewrite_pages;
pub(super) mod rewrite_span;
pub(super) mod sealed_page_repack;
pub(in crate::physical_runtime::record_serving::publication) mod sealed_page_scan;
pub(in crate::physical_runtime::record_serving::publication) mod sealed_repack_source;
pub(super) mod selected_segment_rewrite;
pub(super) mod superseded_inline;

use crate::physical_runtime::record_serving::admission::displaced_segments::SegmentDisplacement;
use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};

#[derive(Default)]
pub(super) struct ArenaCompactionOwner {
    arena_evacuation: Mutex<Option<arena_evacuation::ArenaEvacuationProgress>>,
    extent_copy: Mutex<Option<extent_copy::ExtentCopySession>>,
    copy_obligation: Mutex<Option<extent_copy::SharedCopyObligation>>,
    superseded_inline: Mutex<VecDeque<SegmentDisplacement>>,
    repack_cursor: Mutex<Option<crate::physical_runtime::SealedGeneration>>,
    recovery_horizon: std::sync::atomic::AtomicU64,
}

impl ArenaCompactionOwner {
    pub(super) fn lock_evacuation(
        &self,
    ) -> MutexGuard<'_, Option<arena_evacuation::ArenaEvacuationProgress>> {
        self.arena_evacuation
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    fn lock_copy_session(&self) -> MutexGuard<'_, Option<extent_copy::ExtentCopySession>> {
        self.extent_copy.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock_copy_obligation(&self) -> MutexGuard<'_, Option<extent_copy::SharedCopyObligation>> {
        self.copy_obligation
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }
}
