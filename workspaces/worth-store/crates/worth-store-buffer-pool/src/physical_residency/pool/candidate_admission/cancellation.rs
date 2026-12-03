use super::*;

impl PoolInner {
    pub(crate) fn cancel_candidate(&self, key: PhysicalFrameKey) {
        let mut state = self.lock();
        cancel_candidate_locked(&mut state, key.coordinate);
        self.changed.notify_all();
    }

    pub(crate) fn candidate_allocator_failed(&self, key: PhysicalFrameKey) {
        let mut state = self.lock();
        if matches!(
            state.frames.get(&key.coordinate).map(|entry| &entry.state),
            Some(FrameState::CandidateReserved)
        ) {
            let entry = state
                .frames
                .remove(&key.coordinate)
                .expect("candidate reservation remains present");
            state.accounting.candidate_allocator_failed(
                entry.allocation_scope,
                entry.bytes,
                entry.pins,
            );
            state.loading_frames -= 1;
            state.accounting.finish_loading();
        }
        self.changed.notify_all();
    }
}

pub(super) fn cancel_candidate_locked(state: &mut PoolState, coordinate: RecordFrameCoordinate) {
    if matches!(
        state.frames.get(&coordinate).map(|entry| &entry.state),
        Some(FrameState::CandidateReserved)
    ) {
        let entry = state
            .frames
            .remove(&coordinate)
            .expect("candidate reservation remains present");
        state.accounting.remove_frame(entry.accounting_removal());
        state.loading_frames -= 1;
        state.accounting.finish_loading();
    }
}
