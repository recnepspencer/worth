use super::super::*;

/// The legal eviction order, oldest first, with the bytes and frames it holds.
///
/// Its members are exactly the resident frames the selector may evict, so the
/// totals are the pool's replacement window: linking and unlinking a frame
/// maintain them, and no admission walks the frame table to recount them.
#[derive(Debug, Default)]
pub(in crate::physical_residency::pool) struct EvictionOrder {
    pub(super) head: Option<frame_table::FrameSlotId>,
    tail: Option<frame_table::FrameSlotId>,
    bytes: u64,
    frames: usize,
}

impl EvictionOrder {
    /// Resident bytes and frames the selector can evict.
    pub(in crate::physical_residency::pool) const fn evictable(&self) -> (u64, usize) {
        (self.bytes, self.frames)
    }
}

#[cfg(test)]
impl PoolInner {
    /// The order's totals beside the recount, for replay against the model.
    pub(crate) fn replacement_window(&self) -> ((u64, usize), (u64, usize)) {
        let state = self.lock();
        (state.eviction.evictable(), state.evictable_by_scan())
    }
}

impl PoolState {
    /// The replacement window recounted from every frame's eligibility: the
    /// debug-build cross-check of the order's membership.
    #[cfg(any(test, debug_assertions))]
    pub(in crate::physical_residency::pool) fn evictable_by_scan(&self) -> (u64, usize) {
        self.frames
            .values()
            .filter(|entry| entry.is_evictable())
            .fold((0, 0), |(bytes, frames), entry| {
                (bytes + entry.bytes, frames + 1)
            })
    }

    pub(in crate::physical_residency::pool) fn append_evictable(
        &mut self,
        coordinate: RecordFrameCoordinate,
    ) {
        let slot = self
            .frames
            .slot_id_for_coordinate(coordinate)
            .expect("an evictable frame remains resident");
        let prior_tail = self.eviction.tail;
        let head = self.eviction.head;
        let entry = self
            .frames
            .frame_at_slot_mut(slot)
            .expect("an evictable frame remains resident");
        debug_assert!(
            entry.is_evictable(),
            "only legal evictable frames may enter the eviction order"
        );
        debug_assert!(
            entry.older_evictable.is_none()
                && entry.newer_evictable.is_none()
                && head != Some(slot),
            "already-linked frame cannot be appended to the eviction order twice"
        );
        entry.older_evictable = prior_tail;
        entry.newer_evictable = None;
        let bytes = entry.bytes;
        if let Some(tail) = prior_tail {
            self.frames
                .frame_at_slot_mut(tail)
                .expect("eviction tail remains resident")
                .newer_evictable = Some(slot);
        } else {
            self.eviction.head = Some(slot);
        }
        self.eviction.tail = Some(slot);
        self.eviction.bytes += bytes;
        self.eviction.frames += 1;
    }

    pub(in crate::physical_residency::pool) fn detach_evictable(
        &mut self,
        coordinate: RecordFrameCoordinate,
    ) {
        let Some(slot) = self.frames.slot_id_for_coordinate(coordinate) else {
            return;
        };
        self.detach_evictable_slot(slot);
    }

    pub(super) fn detach_evictable_slot(&mut self, slot: frame_table::FrameSlotId) {
        let entry = self
            .frames
            .frame_at_slot(slot)
            .expect("an eviction-order slot remains resident")
            .1;
        let older = entry.older_evictable;
        let newer = entry.newer_evictable;
        let bytes = entry.bytes;
        if older.is_none() && newer.is_none() && self.eviction.head != Some(slot) {
            return;
        }
        if let Some(older) = older {
            self.frames
                .frame_at_slot_mut(older)
                .expect("older eviction neighbor remains resident")
                .newer_evictable = newer;
        } else {
            self.eviction.head = newer;
        }
        if let Some(newer) = newer {
            self.frames
                .frame_at_slot_mut(newer)
                .expect("newer eviction neighbor remains resident")
                .older_evictable = older;
        } else {
            self.eviction.tail = older;
        }
        let entry = self
            .frames
            .frame_at_slot_mut(slot)
            .expect("detached eviction entry remains resident");
        entry.older_evictable = None;
        entry.newer_evictable = None;
        self.eviction.bytes -= bytes;
        self.eviction.frames -= 1;
    }
}
