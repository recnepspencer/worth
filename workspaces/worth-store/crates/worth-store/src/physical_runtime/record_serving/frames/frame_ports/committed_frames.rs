//! Pool access for WAL-first committed frames: the dirty-frame headroom that
//! bounds the unpublished chain, and the authority that publishes a staged
//! candidate clean after checkpoint writeback.

impl super::RecordFramePorts {
    pub(in crate::physical_runtime::record_serving) fn dirty_frame_headroom(&self) -> (u32, u32) {
        (
            self.staging.dirty_frame_headroom(),
            self.staging.dirty_frame_limit(),
        )
    }

    pub(in crate::physical_runtime::record_serving) fn resident_byte_limit(&self) -> u64 {
        self.staging.resident_byte_limit()
    }

    pub(in crate::physical_runtime::record_serving) fn candidate_clean(
        &self,
    ) -> &crate::physical_runtime::cache::staging::CandidateFrameCleanAuthority {
        self.publisher.candidate_clean()
    }
}
