//! Current records can be inspected without lending their historical columns.
use super::sparse_lease::SparseProbe;
use crate::identity::data::{RecordId, VersionId};
use crate::storage::residency::chunked::slot_range::SlotDomain;
use crate::storage::substrate::{
    AspectVersions, FieldRevisions, RecordArena, RecordKind, SlotView,
};

pub struct RelationalRecordHeadArenaView<'lease, K: RecordKind> {
    arena: &'lease RecordArena<K>,
    /// A sparse lease's coverage of this arena's domain.
    sparse: Option<(SparseProbe<'lease>, SlotDomain)>,
}

impl<K: RecordKind> Copy for RelationalRecordHeadArenaView<'_, K> {}
impl<K: RecordKind> Clone for RelationalRecordHeadArenaView<'_, K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<'lease, K: RecordKind> RelationalRecordHeadArenaView<'lease, K> {
    pub(super) fn new(
        arena: &'lease RecordArena<K>,
        sparse: Option<(SparseProbe<'lease>, SlotDomain)>,
    ) -> Self {
        Self { arena, sparse }
    }

    /// Whether a point question about `slot` is answerable here.
    fn admits(&self, slot: usize) -> bool {
        self.sparse
            .is_none_or(|(probe, domain)| probe.admits(domain, slot))
    }

    /// Whether an enumeration is answerable here; a sparse view records a miss.
    fn whole(&self) -> bool {
        self.sparse.inspect(|(probe, _)| probe.whole()).is_none()
    }

    /// Slots of this arena with nothing admitted, for a refused enumeration.
    fn none_unless_whole(&self) -> usize {
        if self.whole() {
            usize::MAX
        } else {
            0
        }
    }

    pub fn get(&self, id: &RecordId<K::Domain>) -> Option<SlotView<'lease, K>> {
        self.admits(id.slot_index())
            .then(|| self.arena.get(id))
            .flatten()
    }

    pub fn extra_at(&self, slot: usize) -> Option<&'lease K::Extra> {
        self.admits(slot)
            .then(|| self.arena.extra_at(slot))
            .flatten()
    }

    pub fn contains_live_id(&self, id: &RecordId<K::Domain>) -> bool {
        self.admits(id.slot_index()) && self.arena.contains_live_id(id)
    }
    pub fn aspect_versions_at(&self, slot: usize) -> Option<&'lease AspectVersions> {
        self.admits(slot)
            .then(|| self.arena.aspect_versions_at(slot))
            .flatten()
    }
    pub fn field_revisions_at(&self, slot: usize) -> Option<&'lease FieldRevisions> {
        self.admits(slot)
            .then(|| self.arena.field_revisions_at(slot))
            .flatten()
    }

    pub fn created_at_for_slot(&self, slot: usize) -> Option<VersionId> {
        self.admits(slot)
            .then(|| self.arena.created_at_for_slot(slot))
            .flatten()
    }

    pub fn get_slot(&self, slot: usize) -> Option<SlotView<'lease, K>> {
        self.admits(slot)
            .then(|| self.arena.get_slot(slot))
            .flatten()
    }

    /// The region's physical row count, also under a sparse lease.
    pub fn slot_count(&self) -> usize {
        self.sparse
            .map_or(self.arena.slot_count(), |(probe, domain)| {
                probe.slot_count(domain)
            })
    }

    pub fn live_slots(&self) -> impl Iterator<Item = usize> + 'lease {
        let limit = self.none_unless_whole();
        self.arena.live_bitset.set_slots().take(limit)
    }

    pub fn try_live_slots<Stop>(
        &self,
        prepare: impl FnMut(u64, u64) -> Result<(), Stop>,
    ) -> Result<crate::storage::partition::DenseSlotIterator<'lease>, Stop> {
        self.whole();
        self.arena.live_bitset.try_set_slots(prepare)
    }

    pub fn live_count(&self) -> usize {
        self.whole();
        self.arena.live_bitset.count_ones()
    }

    pub fn try_visit_occupied<Stop>(
        &self,
        visit: impl FnMut(crate::storage::substrate::RecordSlotVisit<'_, K>) -> Result<(), Stop>,
    ) -> Result<(), Stop> {
        if !self.whole() {
            return Ok(());
        }
        self.arena.try_visit_occupied(visit)
    }

    pub fn try_occupied_slots<Stop>(
        &self,
        prepare: impl FnMut(u64, u64) -> Result<(), Stop>,
    ) -> Result<
        std::iter::Map<
            crate::storage::substrate::SharedMapIter<'lease, u64, usize>,
            fn((&u64, &usize)) -> usize,
        >,
        Stop,
    > {
        self.whole();
        self.arena.try_occupied_slots(prepare)
    }

    pub fn occupied_slots_iter(&self) -> impl Iterator<Item = usize> + 'lease + use<'lease, K> {
        let limit = self.none_unless_whole();
        self.arena.occupied_slots_iter().take(limit)
    }

    pub fn current_metadata_at(&self, slot: usize) -> Option<&'lease K::Meta> {
        if !self.admits(slot) {
            return None;
        }
        let resident = self.arena.metadata_history_at(slot)?;
        resident
            .len()
            .checked_sub(1)
            .and_then(|last| resident.get(last))
    }
}
