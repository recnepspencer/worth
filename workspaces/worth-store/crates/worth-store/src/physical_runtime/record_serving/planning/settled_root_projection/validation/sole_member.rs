//! A group of one settled member: every WAL-first commit stages its root
//! this way. The member is the group's first, so it shares the group's
//! source root, placement policy and capacity transition, and it is the only
//! member claiming a derived update or anchor advance. Its placements,
//! drops, segment updates and segment removals are keyed maps and sets, so
//! none repeats a key on its own. What remains are the member's own
//! relations, checked in the group admission's order without building a set
//! per claim (`specs/lean/sole_member_projection`):
//!
//! 1. its records are distinct;
//! 2. its payload ranges neither repeat nor overlap;
//! 3. no page is both updated and removed;
//! 4. no record is both dropped and placed.
use std::{collections::BTreeSet, num::NonZeroU64};

use worth_store_physical_format::PersistedRecordIdentity;

use super::{
    insert_payload_range, PreparedPhysicalRootProjection, SettledRootProjectionMergeDenial,
};

/// The sole member's admission: the denial the group admission returns for
/// a group of this one member, or its allocation budget.
pub(super) fn validate_sole_member(
    member: &PreparedPhysicalRootProjection,
) -> Result<NonZeroU64, SettledRootProjectionMergeDenial> {
    if !records_are_distinct(&member.records) {
        return Err(SettledRootProjectionMergeDenial::DuplicateRecord);
    }
    let mut payload_ranges = BTreeSet::new();
    for (artifact, _) in &member.payload_manifests {
        insert_payload_range(&mut payload_ranges, *artifact)?;
    }
    if sorted_keys_intersect(
        member.segment_updates.keys(),
        member.segment_removals.iter(),
    ) {
        return Err(SettledRootProjectionMergeDenial::DuplicateSegmentUpdate);
    }
    if sorted_keys_intersect(member.drop_records.iter(), member.placements.keys()) {
        return Err(SettledRootProjectionMergeDenial::DropConflictsWithPlacement);
    }
    Ok(member.root_publication_allocation_bytes())
}

/// Whether no record repeats. A strictly increasing list, which a batch's
/// generation-ordered identities are, is distinct by one comparison per
/// neighbour; any other order is decided by inserting into a set, as the
/// group admission does.
fn records_are_distinct(records: &[PersistedRecordIdentity]) -> bool {
    if records.windows(2).all(|pair| pair[0] < pair[1]) {
        return true;
    }
    let mut seen = BTreeSet::new();
    records.iter().all(|record| seen.insert(*record))
}

/// Whether two strictly increasing key runs share a key, by one merge walk:
/// O(left + right) comparisons and no allocation.
fn sorted_keys_intersect<'k, K: Ord + 'k>(
    left: impl Iterator<Item = &'k K>,
    right: impl Iterator<Item = &'k K>,
) -> bool {
    let mut right = right.peekable();
    for key in left {
        while right.next_if(|other| *other < key).is_some() {}
        match right.peek() {
            Some(other) if *other == key => return true,
            Some(_) => {}
            None => return false,
        }
    }
    false
}

#[cfg(test)]
#[path = "sole_member/tests.rs"]
mod tests;
