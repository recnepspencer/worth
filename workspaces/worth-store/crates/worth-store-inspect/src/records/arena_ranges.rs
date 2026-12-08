use serde::Serialize;
use worth_store_physical_format::{
    CurrentPhysicalRecordPlacement, DurableFreeSpaceManifestHeader, ExtentArenaRange,
};

use super::Records;
use crate::InspectionDenial as Denial;

const SUBJECT: &str = "extent_arena_ranges";

#[derive(Debug, Default, Serialize)]
pub struct ArenaRangeSummary {
    pub selected_extents: u64,
    pub free_ranges: u64,
    pub arenas_checked: u64,
}

impl Records<'_> {
    pub(crate) fn verify_arena_ranges(&self) -> Result<ArenaRangeSummary, Denial> {
        let header = self.free_space_header()?;
        let limit = self.budget / 4 / std::mem::size_of::<ExtentArenaRange>();
        let mut ranges = Vec::new();
        let mut summary = ArenaRangeSummary::default();
        self.visit_free_space(&mut |entry| {
            if let Some(range) = entry.arena_free_range() {
                include_range(&mut ranges, range, &header, limit)?;
                summary.free_ranges += 1;
            }
            Ok(())
        })?;
        self.visit_routes(&mut |placement| {
            if let CurrentPhysicalRecordPlacement::Extent(extent) = placement {
                include_range(&mut ranges, extent.arena_range(), &header, limit)?;
                summary.selected_extents += 1;
            }
            Ok(())
        })?;

        ranges.sort_unstable_by_key(|range| (range.arena(), range.offset()));
        summary.arenas_checked = u64::from(!ranges.is_empty());
        for [left, right] in ranges.windows(2).map(|pair| [pair[0], pair[1]]) {
            if left.arena() != right.arena() {
                summary.arenas_checked += 1;
            } else if left.end() > right.offset() {
                return Err(Denial::damaged(SUBJECT));
            }
        }
        Ok(summary)
    }
}

fn include_range(
    ranges: &mut Vec<ExtentArenaRange>,
    range: ExtentArenaRange,
    header: &DurableFreeSpaceManifestHeader,
    limit: usize,
) -> Result<(), Denial> {
    let alignment = header.arena_alignment();
    if range.arena().get() >= header.next_arena()
        || range.end() > header.arena_capacity()
        || !range.offset().is_multiple_of(alignment)
        || !range.length().is_multiple_of(alignment)
    {
        return Err(Denial::damaged(SUBJECT));
    }
    if ranges.len() == limit {
        return Err(Denial::memory(SUBJECT));
    }
    if ranges.len() == ranges.capacity() {
        ranges
            .try_reserve_exact((limit - ranges.len()).min(1024))
            .map_err(|_| Denial::memory(SUBJECT))?;
    }
    ranges.push(range);
    Ok(())
}
