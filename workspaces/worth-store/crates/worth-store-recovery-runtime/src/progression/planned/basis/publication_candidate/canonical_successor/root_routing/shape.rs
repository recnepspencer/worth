//! The publishing root step's path-copy shape: which child each routed update
//! or drop belongs to, and the root level that rewrite reaches.
use worth_store_physical_format::{
    ManifestBlockReference, PersistedRecordIdentity, PhysicalRootRoutingBlock,
};

use super::super::super::CandidateBuildDenial;
use super::{IndexedBlock, Update};

/// The root level the path-copied rewrite produces, computed from the selected
/// topology alone so a non-packed result is known before any block is
/// matched. `None` when the rewrite routes nothing.
pub(super) fn rewritten_root_level(
    topology: &[IndexedBlock<'_>],
    root: ManifestBlockReference,
    updates: &[Update],
    drops: &[PersistedRecordIdentity],
    capacity: u16,
) -> Result<Option<u16>, CandidateBuildDenial> {
    if capacity < 2 {
        return Err(CandidateBuildDenial::Invalid);
    }
    let (mut count, mut level) = rewritten_refs(topology, root, updates, drops, capacity)?;
    if count == 0 {
        return Ok(None);
    }
    while count > 1 {
        count = count.div_ceil(usize::from(capacity));
        level = level.checked_add(1).ok_or(CandidateBuildDenial::Invalid)?;
    }
    Ok(Some(level))
}

/// How many same-level references rewriting `reference` emits, and their level.
fn rewritten_refs(
    topology: &[IndexedBlock<'_>],
    reference: ManifestBlockReference,
    updates: &[Update],
    drops: &[PersistedRecordIdentity],
    capacity: u16,
) -> Result<(usize, u16), CandidateBuildDenial> {
    let block = lookup(topology, reference)?;
    if let Some(entries) = block.entries() {
        let held = |key: &PersistedRecordIdentity| {
            entries
                .binary_search_by_key(key, |entry| entry.record())
                .is_ok()
        };
        let inserted = updates.iter().filter(|(key, _)| !held(key)).count();
        let removed = drops.iter().filter(|key| held(key)).count();
        let merged = entries
            .len()
            .checked_add(inserted)
            .and_then(|total| total.checked_sub(removed))
            .ok_or(CandidateBuildDenial::Invalid)?;
        return Ok((merged.div_ceil(usize::from(capacity)), 0));
    }
    let children = block.children().ok_or(CandidateBuildDenial::Invalid)?;
    let mut emitted = 0usize;
    for (child, child_updates, child_drops) in assign(children, updates, drops) {
        emitted += if child_updates.is_empty() && child_drops.is_empty() {
            1
        } else {
            rewritten_refs(topology, *child, child_updates, child_drops, capacity)?.0
        };
    }
    Ok((emitted.div_ceil(usize::from(capacity)), block.level()))
}

pub(super) fn lookup<'a>(
    topology: &[IndexedBlock<'a>],
    reference: ManifestBlockReference,
) -> Result<&'a PhysicalRootRoutingBlock, CandidateBuildDenial> {
    let key = (reference.generation(), reference.block());
    topology
        .binary_search_by_key(&key, |(key, _)| *key)
        .map(|index| topology[index].1)
        .map_err(|_| CandidateBuildDenial::Invalid)
}

/// Each child's sorted updates and drops: the first child whose last record
/// is at or after the key, else the last child (the publishing assignment).
pub(super) fn assign<'c, 'u>(
    children: &'c [ManifestBlockReference],
    updates: &'u [Update],
    drops: &'u [PersistedRecordIdentity],
) -> impl Iterator<
    Item = (
        &'c ManifestBlockReference,
        &'u [Update],
        &'u [PersistedRecordIdentity],
    ),
> {
    let (mut update_start, mut drop_start) = (0, 0);
    children.iter().enumerate().map(move |(index, child)| {
        let last = index + 1 == children.len();
        let update_end = if last {
            updates.len()
        } else {
            update_start + updates[update_start..].partition_point(|(key, _)| *key <= child.last())
        };
        let drop_end = if last {
            drops.len()
        } else {
            drop_start + drops[drop_start..].partition_point(|key| *key <= child.last())
        };
        let assigned = (
            child,
            &updates[update_start..update_end],
            &drops[drop_start..drop_end],
        );
        (update_start, drop_start) = (update_end, drop_end);
        assigned
    })
}
