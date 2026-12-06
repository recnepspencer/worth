use worth_store_physical_format::{ManifestBlockReference, PersistedRecordIdentity};

use super::super::{ManifestDiscoveryCounterSnapshot, ManifestLookupFailure};
use super::leaf_updates::{DropRun, UpdateRun};

/// Each child's run of the sorted updates and drops. A record belongs to the
/// child the clamped partition point over the children's last keys names.
/// Admitted children are strictly ordered (`last < next first`) and the
/// records strictly increase, so that child never moves left: each child's
/// records are one contiguous run, handed down as a borrowed slice rather
/// than copied into a map per child (`specs/lean/contiguous_update_runs`).
/// A child index that decreases is damage the admitted tree cannot show.
pub(super) fn assign_updates<'run, 'u>(
    children: &[ManifestBlockReference],
    updates: &'run UpdateRun<'u>,
    drops: &'run DropRun<'u>,
    discovery: &mut ManifestDiscoveryCounterSnapshot,
) -> Result<Vec<(&'run UpdateRun<'u>, &'run DropRun<'u>)>, ManifestLookupFailure> {
    let mut child_of = |record: PersistedRecordIdentity| {
        let (index, comparisons) =
            super::super::super::counted_search::partition_point(children, |child| {
                child.last() < record
            });
        discovery.observe_comparisons(comparisons);
        index.min(children.len().saturating_sub(1))
    };
    let update_runs = run_lengths(
        children.len(),
        updates.iter().map(|(record, _)| child_of(**record)),
    )?;
    let drop_runs = run_lengths(
        children.len(),
        drops.iter().map(|record| child_of(**record)),
    )?;
    let (mut updates, mut drops) = (updates, drops);
    Ok(update_runs
        .into_iter()
        .zip(drop_runs)
        .map(|(update_run, drop_run)| {
            let (child_updates, rest) = updates.split_at(update_run);
            updates = rest;
            let (child_drops, rest) = drops.split_at(drop_run);
            drops = rest;
            (child_updates, child_drops)
        })
        .collect())
}

/// How many records each of `children` children takes, from the child index
/// of each record in record order.
fn run_lengths(
    children: usize,
    child_indices: impl Iterator<Item = usize>,
) -> Result<Vec<usize>, ManifestLookupFailure> {
    let mut lengths = vec![0_usize; children];
    let mut previous = 0;
    for index in child_indices {
        if index < previous {
            return Err(ManifestLookupFailure::Damaged);
        }
        previous = index;
        lengths[index] += 1;
    }
    Ok(lengths)
}

#[cfg(test)]
#[path = "assignment_tests.rs"]
mod tests;
