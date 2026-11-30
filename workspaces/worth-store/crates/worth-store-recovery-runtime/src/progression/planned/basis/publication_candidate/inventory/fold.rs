//! Last-wins current inventory folding with bounded contiguous backing.

use super::*;

pub(super) fn fold_segments(
    source: &RecoverySelectedSourceInventory,
    updates: &[RecoverySegmentRoutingAction],
    allowance: &mut PlanningResidentAllowance,
) -> Result<Vec<RecordSegmentPageManifestEntry>, CandidateBuildDenial> {
    let count = source
        .segment_pages
        .len()
        .checked_add(updates.len())
        .ok_or(CandidateBuildDenial::Invalid)?;
    let mut events = allowance.reserve::<(
        SegmentPageKey,
        usize,
        Option<RecordSegmentPageManifestEntry>,
    )>(count)?;
    for (ordinal, page) in source.segment_pages.values().enumerate() {
        events.push((SegmentPageKey::from(page.entry), ordinal, Some(page.entry)));
    }
    for (index, update) in updates.iter().enumerate() {
        let ordinal = source
            .segment_pages
            .len()
            .checked_add(index)
            .ok_or(CandidateBuildDenial::Invalid)?;
        let (segment, page) = update.key();
        let key = SegmentPageKey::new(
            worth_store_physical_format::PhysicalSegmentId::from_raw(segment)
                .map_err(|_| CandidateBuildDenial::Invalid)?,
            worth_store_physical_format::PhysicalPageId::from_raw(page)
                .map_err(|_| CandidateBuildDenial::Invalid)?,
        );
        events.push((key, ordinal, update.update()));
    }
    events.sort_unstable_by_key(|event| (event.0, event.1));
    let mut result = allowance.reserve::<RecordSegmentPageManifestEntry>(events.len())?;
    let mut index = 0;
    while index < events.len() {
        let key = events[index].0;
        // One key's events in ordinal order: the source entry (if any), then
        // each update. A removal names a page the run holds at that point,
        // so removing a page twice, or one never held, refuses.
        let mut held = None;
        while index < events.len() && events[index].0 == key {
            held = match (held, events[index].2) {
                (_, Some(entry)) => Some(entry),
                (Some(_), None) => None,
                (None, None) => {
                    release(events, allowance)?;
                    release(result, allowance)?;
                    return Err(CandidateBuildDenial::Invalid);
                }
            };
            index += 1;
        }
        if let Some(entry) = held {
            result.push(entry);
        }
    }
    release(events, allowance)?;
    Ok(result)
}

pub(super) fn fold_free(
    source: &RecoverySelectedSourceInventory,
    root_states: &[PersistedPhysicalRecoveryRootState],
    allowance: &mut PlanningResidentAllowance,
) -> Result<Vec<RecordFreeSpaceManifestEntry>, CandidateBuildDenial> {
    let inline_count = root_states
        .iter()
        .try_fold(0_usize, |count, state| {
            count.checked_add(state.inline_allocations().len())
        })
        .ok_or(CandidateBuildDenial::Invalid)?;
    let count = source
        .free_entries
        .len()
        .checked_add(inline_count)
        .ok_or(CandidateBuildDenial::Invalid)?;
    let mut events =
        allowance.reserve::<(FreeSpaceKey, usize, Option<RecordFreeSpaceManifestEntry>)>(count)?;
    for (ordinal, entry) in source.free_entries.iter().copied().enumerate() {
        events.push((FreeSpaceKey::from(entry), ordinal, Some(entry)));
    }
    let mut ordinal = source.free_entries.len();
    for state in root_states {
        for allocation in state.inline_allocations() {
            let segment = allocation.segment();
            let key = FreeSpaceKey::inline(segment.segment_id().get())
                .ok_or(CandidateBuildDenial::Invalid)?;
            let entry = if allocation.used_pages() < allocation.page_capacity() {
                Some(
                    RecordFreeSpaceManifestEntry::inline_frontier(
                        segment.segment_id().get(),
                        u64::from(allocation.used_pages() + 1),
                        u64::from(allocation.page_capacity() - allocation.used_pages()),
                        segment.generation().get(),
                    )
                    .ok_or(CandidateBuildDenial::Invalid)?,
                )
            } else {
                None
            };
            events.push((key, ordinal, entry));
            ordinal = ordinal
                .checked_add(1)
                .ok_or(CandidateBuildDenial::Invalid)?;
        }
    }
    events.sort_unstable_by_key(|event| (event.0, event.1));
    let mut result = allowance.reserve::<RecordFreeSpaceManifestEntry>(events.len())?;
    let mut index = 0;
    while index < events.len() {
        let key = events[index].0;
        let mut next = index + 1;
        while next < events.len() && events[next].0 == key {
            next += 1;
        }
        if let Some(entry) = events[next - 1].2 {
            result.push(entry);
        }
        index = next;
    }
    release(events, allowance)?;
    Ok(result)
}

fn release<T>(
    values: Vec<T>,
    allowance: &mut PlanningResidentAllowance,
) -> Result<(), CandidateBuildDenial> {
    let bytes = PlanningResidentAllowance::vector_bytes(&values)?;
    drop(values);
    allowance.release(bytes);
    Ok(())
}
