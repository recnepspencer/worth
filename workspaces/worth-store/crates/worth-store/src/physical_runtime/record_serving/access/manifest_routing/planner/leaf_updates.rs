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
/// `entries` is a decoded leaf, so its records strictly increase. The merge
/// is driven by the sorted updates: the untouched run of entries below each
/// update or drop is copied as one slice, an update replaces or inserts the
/// route of its record, and a drop then removes whatever route the record
/// has. The result is the record-order map merge of the three runs, entry
/// for entry, with the same insert and removal counts
/// (`specs/lean/leaf_merge_runs`). O(entries + updates + drops) comparisons.
pub(super) fn merge_leaf(
    entries: &[CurrentPhysicalRecordPlacement],
    updates: &UpdateRun<'_>,
    drops: &DropRun<'_>,
) -> LeafMerge {
    debug_assert!(entries
        .windows(2)
        .all(|pair| pair[0].record() < pair[1].record()));
    let mut merge = RunMerge {
        merged: Vec::with_capacity(entries.len() + updates.len()),
        rest: entries,
        inserted: 0,
        removed: 0,
    };
    let mut drops = drops.iter().copied().peekable();
    for (record, placement) in updates.iter().copied() {
        while let Some(dropped) = drops.next_if(|dropped| *dropped < record) {
            if merge.take_entry(*dropped).is_some() {
                merge.removed += 1;
            }
        }
        if merge.take_entry(*record).is_none() {
            merge.inserted += 1;
        }
        if drops.next_if(|dropped| *dropped == record).is_some() {
            merge.removed += 1;
        } else {
            merge.merged.push(*placement);
        }
    }
    for dropped in drops {
        if merge.take_entry(*dropped).is_some() {
            merge.removed += 1;
        }
    }
    merge.merged.extend_from_slice(merge.rest);
    LeafMerge {
        entries: merge.merged,
        inserted: merge.inserted,
        removed: merge.removed,
    }
}

/// A merge in progress: the merged prefix and the entries not yet passed.
struct RunMerge<'e> {
    merged: Vec<CurrentPhysicalRecordPlacement>,
    rest: &'e [CurrentPhysicalRecordPlacement],
    inserted: u64,
    removed: u64,
}

impl RunMerge<'_> {
    /// Copies the entries below `record` as one run, then takes the entry for
    /// `record` itself, if the leaf has one, without keeping it.
    fn take_entry(
        &mut self,
        record: PersistedRecordIdentity,
    ) -> Option<CurrentPhysicalRecordPlacement> {
        let below = self
            .rest
            .iter()
            .position(|entry| entry.record() >= record)
            .unwrap_or(self.rest.len());
        let (untouched, rest) = self.rest.split_at(below);
        self.merged.extend_from_slice(untouched);
        let (current, rest) = match rest.split_first() {
            Some((entry, after)) if entry.record() == record => (Some(*entry), after),
            _ => (None, rest),
        };
        self.rest = rest;
        current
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
