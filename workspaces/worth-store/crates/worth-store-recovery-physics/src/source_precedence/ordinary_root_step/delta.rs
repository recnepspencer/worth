//! The inventory one or more ordinary members leave behind, folded member by
//! member from the source's routes, segment pages and free space. One member
//! is one fold step; a collapsed WAL-first run folds each of its members in
//! WAL order over the inventory the previous one left, so a run is checked
//! by exactly the predicate each of its steps would have been.

use super::*;

/// The source inventory advanced by every member applied so far.
pub(super) struct InventoryFold<'a> {
    source: ReleasedInventoryView<'a>,
    routes: BTreeMap<PersistedRecordIdentity, CurrentPhysicalRecordPlacement>,
    pages: BTreeMap<SegmentPageKey, RecordSegmentPageManifestEntry>,
    free: BTreeMap<FreeSpaceKey, RecordFreeSpaceManifestEntry>,
    distinct: [bool; 3],
    next_arena: u64,
    next_segment: u64,
    next_page: u64,
    next_extent: u64,
    generation: u64,
}

impl<'a> InventoryFold<'a> {
    pub(super) fn begin(source: ReleasedInventoryView<'a>) -> Self {
        let routes = source
            .routes
            .iter()
            .map(|route| (route.record(), *route))
            .collect::<BTreeMap<_, _>>();
        let pages = source
            .segments
            .iter()
            .map(|entry| (SegmentPageKey::from(*entry), *entry))
            .collect::<BTreeMap<_, _>>();
        let free = source
            .free_entries
            .iter()
            .map(|entry| (FreeSpaceKey::from(*entry), *entry))
            .collect::<BTreeMap<_, _>>();
        let distinct = [
            routes.len() == source.routes.len(),
            pages.len() == source.segments.len(),
            free.len() == source.free_entries.len(),
        ];
        Self {
            source,
            routes,
            pages,
            free,
            distinct,
            next_arena: source.free.next_arena(),
            next_segment: source.free.next_segment(),
            next_page: source.free.next_page(),
            next_extent: source.free.next_extent(),
            generation: source.root.generation(),
        }
    }

    /// Applies one member to the routes. False where it drops a record the
    /// inventory does not route, or replaces an extent placement.
    pub(super) fn apply_routes(
        &mut self,
        projection: &PersistedPhysicalRecoveryProjection,
    ) -> bool {
        let dropped = projection.operation().retired_records();
        if !self.distinct[0] || dropped.windows(2).any(|pair| pair[0] >= pair[1]) {
            return false;
        }
        let mut prior = BTreeMap::new();
        for record in dropped {
            match self.routes.remove(record) {
                Some(route) => prior.insert(*record, route),
                None => return false,
            };
        }
        for placement in projection.placements() {
            if dropped.binary_search(&placement.record()).is_ok() {
                let CurrentPhysicalRecordPlacement::Inline(retired) = placement else {
                    return false;
                };
                let matching_source = prior
                    .get(&placement.record())
                    .is_some_and(|route| retired_witness_matches(*route, *retired));
                let shared_rewrite_page = projection.placements().iter().any(|candidate| {
                    dropped.binary_search(&candidate.record()).is_err()
                        && matches!(candidate, CurrentPhysicalRecordPlacement::Inline(live)
                            if live.page_cell() == retired.page_cell())
                });
                if !matching_source || !shared_rewrite_page {
                    return false;
                }
                continue;
            }
            if self
                .routes
                .insert(placement.record(), *placement)
                .is_some_and(|prior| matches!(prior, CurrentPhysicalRecordPlacement::Extent(_)))
            {
                return false;
            }
        }
        true
    }

    /// Applies one member to the segment membership. False where it removes
    /// a page the membership does not hold.
    pub(super) fn apply_segments(
        &mut self,
        projection: &PersistedPhysicalRecoveryProjection,
    ) -> bool {
        if !self.distinct[1] {
            return false;
        }
        for update in projection.segment_updates() {
            self.pages.insert(SegmentPageKey::from(*update), *update);
        }
        projection
            .segment_removals()
            .iter()
            .all(|removal| self.pages.remove(removal).is_some())
    }

    /// Applies one member to the free space its result root (the next
    /// generation) records. False where a placement is not carved from a free
    /// range of the inventory it extends.
    pub(super) fn apply_free(
        &mut self,
        projection: &PersistedPhysicalRecoveryProjection,
        limit: u64,
    ) -> Result<bool, OrdinaryRootStepDenial> {
        use OrdinaryRootStepDenial as Denial;
        if !self.distinct[2] {
            return Ok(false);
        }
        let generation = self.generation.checked_add(1).ok_or(Denial::InvalidDelta)?;
        let free = &mut self.free;
        for allocation in projection.root_state().inline_allocations() {
            let key = FreeSpaceKey::inline(allocation.segment().segment_id().get())
                .ok_or(Denial::InvalidDelta)?;
            if allocation.used_pages() < allocation.page_capacity() {
                let entry = RecordFreeSpaceManifestEntry::inline_frontier(
                    allocation.segment().segment_id().get(),
                    u64::from(allocation.used_pages()) + 1,
                    u64::from(allocation.page_capacity() - allocation.used_pages()),
                    allocation.segment().generation().get(),
                )
                .ok_or(Denial::InvalidDelta)?;
                free.insert(key, entry);
            } else {
                free.remove(&key);
            }
        }
        let mut ranges = projection
            .placements()
            .iter()
            .filter_map(|placement| match placement {
                CurrentPhysicalRecordPlacement::Extent(extent) => Some(extent.arena_range()),
                CurrentPhysicalRecordPlacement::Inline(_) => None,
            })
            .collect::<Vec<_>>();
        ranges.sort_unstable_by_key(|range| (range.arena(), range.offset()));
        let first = self.next_arena;
        let next_arena = ranges
            .iter()
            .try_fold(first, |next, range| {
                range
                    .arena()
                    .get()
                    .checked_add(1)
                    .map(|candidate| next.max(candidate))
            })
            .ok_or(Denial::InvalidDelta)?;
        let header = self.source.free;
        let entries = RootHistoryAllowance::entries(limit);
        entries
            .admit(next_arena - first)
            .map_err(Denial::BoundExceeded)?;
        for id in first..next_arena {
            entries
                .admit(free.len() as u64 + 1)
                .map_err(Denial::BoundExceeded)?;
            let range = ExtentArenaRange::new(
                ExtentArenaId::new(id).ok_or(Denial::InvalidDelta)?,
                0,
                header.arena_capacity(),
            )
            .ok_or(Denial::InvalidDelta)?;
            insert(free, range, generation)?;
        }
        for range in ranges {
            entries
                .admit(free.len() as u64)
                .map_err(Denial::BoundExceeded)?;
            if range.end() > header.arena_capacity()
                || range.offset() % header.arena_alignment() != 0
                || range.length() % header.arena_alignment() != 0
            {
                return Ok(false);
            }
            let key = FreeSpaceKey::arena(range.arena(), range.offset());
            let available = free
                .range(..=key)
                .next_back()
                .and_then(|(_, entry)| entry.arena_free_range())
                .filter(|available| {
                    available.arena() == range.arena()
                        && available.offset() <= range.offset()
                        && available.end() >= range.end()
                });
            let Some(available) = available else {
                return Ok(false);
            };
            free.remove(&FreeSpaceKey::arena(available.arena(), available.offset()));
            if available.offset() < range.offset() {
                let before = range.offset() - available.offset();
                let before = ExtentArenaRange::new(range.arena(), available.offset(), before)
                    .ok_or(Denial::InvalidDelta)?;
                insert(free, before, generation)?;
            }
            if range.end() < available.end() {
                let after = available.end() - range.end();
                let after = ExtentArenaRange::new(range.arena(), range.end(), after)
                    .ok_or(Denial::InvalidDelta)?;
                insert(free, after, generation)?;
            }
        }
        self.next_segment = projection
            .root_state()
            .inline_allocations()
            .iter()
            .try_fold(self.next_segment, |next, allocation| {
                allocation
                    .segment()
                    .segment_id()
                    .get()
                    .checked_add(1)
                    .map(|candidate| next.max(candidate))
            })
            .ok_or(Denial::InvalidDelta)?;
        self.next_arena = next_arena;
        self.generation = generation;
        Ok(true)
    }

    /// Carries the page and extent frontiers past every route an applied
    /// member left in an intermediate root that never reached media; the
    /// last member's routes are the result's own, read in `free_matches`.
    pub(super) fn settle_intermediate(&mut self) -> Result<(), OrdinaryRootStepDenial> {
        (self.next_page, self.next_extent) =
            frontiers(self.routes.values(), (self.next_page, self.next_extent))
                .ok_or(OrdinaryRootStepDenial::InvalidDelta)?;
        Ok(())
    }

    pub(super) fn routes_match(&self, result: ReleasedInventoryView<'_>) -> bool {
        self.routes.len() == result.routes.len()
            && self
                .routes
                .values()
                .copied()
                .eq(result.routes.iter().copied())
    }

    pub(super) fn segments_match(&self, result: ReleasedInventoryView<'_>) -> bool {
        self.pages.len() == result.segments.len()
            && self
                .pages
                .values()
                .copied()
                .eq(result.segments.iter().copied())
    }

    /// Whether `result` records exactly the folded free space, frontiers
    /// and the free-space tree capacity the last member declared.
    pub(super) fn free_matches(
        &self,
        result: ReleasedInventoryView<'_>,
        node_capacity: u16,
    ) -> Result<bool, OrdinaryRootStepDenial> {
        let source = self.source.free;
        let (next_page, next_extent) =
            frontiers(result.routes.iter(), (self.next_page, self.next_extent))
                .ok_or(OrdinaryRootStepDenial::InvalidDelta)?;
        Ok(self.free.len() == result.free_entries.len()
            && self
                .free
                .values()
                .copied()
                .eq(result.free_entries.iter().copied())
            && result.free.next_segment() == self.next_segment
            && result.free.next_page() == next_page
            && result.free.next_extent() == next_extent
            && result.free.next_arena() == self.next_arena
            && result.free.tree_identity() == source.tree_identity()
            && result.free.node_capacity() == node_capacity
            && result.free.segment_page_capacity() == source.segment_page_capacity()
            && result.free.arena_capacity() == source.arena_capacity()
            && result.free.arena_alignment() == source.arena_alignment()
            && result.free.tier_epoch_start() == source.tier_epoch_start())
    }
}

fn frontiers<'r>(
    routes: impl Iterator<Item = &'r CurrentPhysicalRecordPlacement>,
    start: (u64, u64),
) -> Option<(u64, u64)> {
    routes
        .into_iter()
        .try_fold(start, |(page, extent), route| match route {
            CurrentPhysicalRecordPlacement::Inline(inline) => inline
                .page()
                .get()
                .checked_add(1)
                .map(|candidate| (page.max(candidate), extent)),
            CurrentPhysicalRecordPlacement::Extent(value) => value
                .extent()
                .get()
                .checked_add(1)
                .map(|candidate| (page, extent.max(candidate))),
        })
}

#[cfg(test)]
pub(super) fn routes_match(
    source: ReleasedInventoryView<'_>,
    result: ReleasedInventoryView<'_>,
    projection: &PersistedPhysicalRecoveryProjection,
) -> Result<bool, OrdinaryRootStepDenial> {
    let mut fold = InventoryFold::begin(source);
    Ok(fold.apply_routes(projection) && fold.routes_match(result))
}

#[cfg(test)]
pub(super) fn segments_match(
    source: ReleasedInventoryView<'_>,
    result: ReleasedInventoryView<'_>,
    projection: &PersistedPhysicalRecoveryProjection,
) -> Result<bool, OrdinaryRootStepDenial> {
    let mut fold = InventoryFold::begin(source);
    Ok(fold.apply_segments(projection) && fold.segments_match(result))
}

#[cfg(test)]
pub(super) fn free_matches(
    source: ReleasedInventoryView<'_>,
    result: ReleasedInventoryView<'_>,
    projection: &PersistedPhysicalRecoveryProjection,
    limit: u64,
) -> Result<bool, OrdinaryRootStepDenial> {
    let mut fold = InventoryFold::begin(source);
    Ok(fold.apply_free(projection, limit)?
        && fold.free_matches(
            result,
            projection.root_state().successor_manifest_capacity(),
        )?)
}

pub(super) fn retired_witness_matches(
    source: CurrentPhysicalRecordPlacement,
    projected: worth_store_physical_format::DurableInlineRecordPlacement,
) -> bool {
    let CurrentPhysicalRecordPlacement::Inline(source) = source else {
        return false;
    };
    // C.9 may carry a dropped record into the newly written page while the
    // successor root unroutes it. Stable slot/content identity must still
    // match the selected source; only the page/segment generation may advance.
    source.record() == projected.record()
        && source.segment() == projected.segment()
        && source.page() == projected.page()
        && source.slot() == projected.slot()
        && source.slot_generation() == projected.slot_generation()
        && source.segment_page_capacity() == projected.segment_page_capacity()
        && source.payload_bytes() == projected.payload_bytes()
        && source.route_metadata() == projected.route_metadata()
        && projected.segment_generation() >= source.segment_generation()
        && projected.page_generation() >= source.page_generation()
}

fn insert(
    free: &mut BTreeMap<FreeSpaceKey, RecordFreeSpaceManifestEntry>,
    range: ExtentArenaRange,
    generation: u64,
) -> Result<(), OrdinaryRootStepDenial> {
    let entry = RecordFreeSpaceManifestEntry::arena_range(range, generation)
        .ok_or(OrdinaryRootStepDenial::InvalidDelta)?;
    if free.insert(FreeSpaceKey::from(entry), entry).is_some() {
        return Err(OrdinaryRootStepDenial::InvalidDelta);
    }
    Ok(())
}
