use worth_store_physical_format::{CurrentPhysicalRecordPlacement, PersistedRecordIdentity};

use super::super::ManifestLookupFailure;

/// Updates in strictly increasing record order: a borrowed run of the
/// commit's placement map.
pub(super) type UpdateRun<'u> = [(
    &'u PersistedRecordIdentity,
    &'u CurrentPhysicalRecordPlacement,
)];

/// Drops in strictly increasing record order.
pub(super) type DropRun<'u> = [&'u PersistedRecordIdentity];

pub(super) struct LeafMerge {
    pub(super) entries: Vec<CurrentPhysicalRecordPlacement>,
    pub(super) inserted: u64,
    pub(super) removed: u64,
}

/// This is the incremental path-copy leaf transformation, before the writer
/// emits authenticated successor blocks. The caller checks the global drop
/// count because a missing identity may sort into another leaf.
///
/// `entries` is a decoded leaf, so its records strictly increase. The three
/// sorted inputs merge in one pass: an update replaces or inserts the route
/// of its record, and a drop then removes whatever route the record has.
pub(super) fn merge_leaf(
    entries: &[CurrentPhysicalRecordPlacement],
    updates: &UpdateRun<'_>,
    drops: &DropRun<'_>,
) -> LeafMerge {
    debug_assert!(entries
        .windows(2)
        .all(|pair| pair[0].record() < pair[1].record()));
    let mut merged = Vec::with_capacity(entries.len() + updates.len());
    let mut entries = entries.iter().copied().peekable();
    let mut updates = updates.iter().copied().peekable();
    let mut drops = drops.iter().copied().peekable();
    let (mut inserted, mut removed) = (0, 0);
    while let Some(record) = [
        entries.peek().map(|entry| entry.record()),
        updates.peek().map(|(record, _)| **record),
        drops.peek().map(|record| **record),
    ]
    .into_iter()
    .flatten()
    .min()
    {
        let current = entries.next_if(|entry| entry.record() == record);
        let update = updates.next_if(|(updated, _)| **updated == record);
        let dropped = drops.next_if(|dropped| **dropped == record).is_some();
        if update.is_some() && current.is_none() {
            inserted += 1;
        }
        match (update.map(|(_, placement)| *placement).or(current), dropped) {
            (Some(_), true) => removed += 1,
            (Some(route), false) => merged.push(route),
            (None, _) => {}
        }
    }
    LeafMerge {
        entries: merged,
        inserted,
        removed,
    }
}

pub(super) fn require_complete_drop(
    removed: u64,
    requested: usize,
) -> Result<(), ManifestLookupFailure> {
    (usize::try_from(removed).ok() == Some(requested))
        .then_some(())
        .ok_or(ManifestLookupFailure::Damaged)
}

#[cfg(test)]
mod tests;
