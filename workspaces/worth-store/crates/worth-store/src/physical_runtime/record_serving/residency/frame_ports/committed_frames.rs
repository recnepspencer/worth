//! Pool access for WAL-first committed frames: the dirty-frame headroom that
//! bounds the unpublished chain, and the authority that publishes a staged
//! candidate clean after checkpoint writeback.

impl super::RecordFramePorts {
    pub(in crate::physical_runtime::record_serving) fn dirty_frame_headroom(&self) -> (u32, u32) {
        (
            self.pool.dirty_frame_headroom(),
            self.pool.dirty_frame_limit(),
        )
    }

    pub(in crate::physical_runtime::record_serving) fn resident_byte_limit(&self) -> u64 {
        self.pool.resident_byte_limit()
    }

    pub(in crate::physical_runtime::record_serving) fn candidate_clean(
        &self,
    ) -> &worth_store_buffer_pool::CandidateFrameCleanAuthority {
        self.publisher.candidate_clean()
    }
}
