//! The free-space publishing step's path-copy shape: which child each update
//! belongs to, and the root level that rewrite reaches.
use worth_store_physical_format::{FreeSpaceBlockReference, FreeSpaceKey};

use super::super::super::CandidateBuildDenial;
use super::{Change, Topology, Update};

/// The root level the path-copied rewrite of `root` produces, computed from
/// the selected topology alone so a non-packed result is known before any
/// block is produced. `None` when the rewrite keeps no entry.
pub(super) fn rewritten_root_level(
    topology: &Topology,
    root: FreeSpaceBlockReference,
    updates: &[Update],
    rewrite_all: bool,
    capacity: u16,
) -> Result<Option<u16>, CandidateBuildDenial> {
    if capacity < 2 {
        return Err(CandidateBuildDenial::Invalid);
    }
    let shape = Shape {
        topology,
        rewrite_all,
        capacity: usize::from(capacity),
    };
    let (mut count, mut level) = shape.rewritten_refs(root, updates, true)?;
    if count == 0 {
        return Ok(None);
    }
    while count > 1 {
        count = count.div_ceil(shape.capacity);
        level = level.checked_add(1).ok_or(CandidateBuildDenial::Invalid)?;
    }
    Ok(Some(level))
}

struct Shape<'a> {
    topology: &'a Topology,
    rewrite_all: bool,
    capacity: usize,
}

impl Shape<'_> {
    /// How many references rewriting `reference` emits, and the level of the
    /// first: the only level a following branch write reads.
    fn rewritten_refs(
        &self,
        reference: FreeSpaceBlockReference,
        updates: &[Update],
        at_root: bool,
    ) -> Result<(usize, u16), CandidateBuildDenial> {
        let block = lookup(self.topology, reference)?;
        if let Some(entries) = block.entries() {
            let held = |key: &FreeSpaceKey| {
                entries
                    .binary_search_by_key(key, |entry| FreeSpaceKey::from(*entry))
                    .is_ok()
            };
            let (mut inserted, mut removed) = (0usize, 0usize);
            for (key, change) in updates {
                match change {
                    Change::Available(_) if !held(key) => inserted += 1,
                    Change::Exhausted if held(key) => removed += 1,
                    Change::Available(_) | Change::Exhausted => {}
                }
            }
            let merged = entries
                .len()
                .checked_add(inserted)
                .and_then(|total| total.checked_sub(removed))
                .ok_or(CandidateBuildDenial::Invalid)?;
            return Ok((merged.div_ceil(self.capacity), 0));
        }
        let children = block.children().ok_or(CandidateBuildDenial::Invalid)?;
        let (mut count, mut first_level) = (0usize, None);
        for (child, child_updates) in assign(children, updates) {
            let (emitted, level) = if !self.rewrite_all && child_updates.is_empty() {
                (1, child.level())
            } else {
                self.rewritten_refs(*child, child_updates, false)?
            };
            if emitted != 0 && first_level.is_none() {
                first_level = Some(level);
            }
            count = count
                .checked_add(emitted)
                .ok_or(CandidateBuildDenial::Invalid)?;
        }
        let Some(first_level) = first_level else {
            return Ok((0, 0));
        };
        // The publishing root keeps its one surviving child as the root.
        if at_root && !self.rewrite_all && count == 1 {
            return Ok((1, first_level));
        }
        let level = first_level
            .checked_add(1)
            .ok_or(CandidateBuildDenial::Invalid)?;
        Ok((count.div_ceil(self.capacity), level))
    }
}

pub(super) fn lookup(
    topology: &Topology,
    reference: FreeSpaceBlockReference,
) -> Result<&worth_store_physical_format::PhysicalFreeSpaceMembershipBlock, CandidateBuildDenial> {
    topology
        .get(&(reference.generation(), reference.block()))
        .ok_or(CandidateBuildDenial::Invalid)
}

/// Each child's sorted updates: the first child whose last key is at or
/// after the update's, else the last child (the publishing assignment).
pub(super) fn assign<'c, 'u>(
    children: &'c [FreeSpaceBlockReference],
    updates: &'u [Update],
) -> impl Iterator<Item = (&'c FreeSpaceBlockReference, &'u [Update])> {
    let mut start = 0;
    children.iter().enumerate().map(move |(index, child)| {
        let end = if index + 1 == children.len() {
            updates.len()
        } else {
            start + updates[start..].partition_point(|(key, _)| *key <= child.last())
        };
        let assigned = (child, &updates[start..end]);
        start = end;
        assigned
    })
}
