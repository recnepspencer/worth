//! Rows a commit writes at produced keys. Each is shadowed by its producer,
//! which every reader of the key reads instead, so the write seeds nothing.
//! A range read over such a key still sees its summary move with the write,
//! and would re-run its reader at its next check, or refuse to hydrate,
//! for a row it never shows. So a range read whose only writes in a commit
//! were at produced keys moves its summary with them, where it held before
//! the commit: a producer written into the range it scans, as a total kept
//! beside the rows it sums, leaves that range read standing.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_ptree::{CountAndMaxStamp, PTree, RegionLaw};

use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::dependency::Dep;
use crate::graph::Graph;

/// The range reads a commit's produced-key writes fell in, and each written
/// source's rows from before the commit.
pub(super) struct Shadowed<K, R, N: GraphStore<K, R>> {
    before: Vec<(usize, PTree<K, R, CountAndMaxStamp, N>)>,
    ranges: Vec<(usize, u32)>,
}

impl<K, R, N: GraphStore<K, R>> Shadowed<K, R, N> {
    pub(super) const fn new() -> Self {
        Self {
            before: Vec::new(),
            ranges: Vec::new(),
        }
    }

    /// Keeps `rows`, the rows of `source` the commit replaces.
    pub(super) fn replaced(&mut self, source: usize, rows: PTree<K, R, CountAndMaxStamp, N>) {
        self.before.push((source, rows));
    }

    /// Notes that a produced-key write fell in range read `ordinal` of
    /// `node`.
    pub(super) fn fell_in(&mut self, node: usize, ordinal: u32) {
        self.ranges.push((node, ordinal));
    }
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// Moves the summary of every range read `shadowed` noted to the
    /// commit's rows, unless a write its reader can see also reached that
    /// reader, which `seeds` then holds, or the read did not hold before
    /// the commit. A summary that cannot be read is left as it was: the
    /// read then fails its next check and its reader re-runs.
    pub(super) fn resummarize(&mut self, shadowed: Shadowed<K, R, N>, seeds: &[usize]) {
        let Shadowed { before, ranges } = shadowed;
        if ranges.is_empty() {
            return;
        }
        let seeded: BTreeSet<usize> = seeds.iter().copied().collect();
        let ranges: BTreeSet<(usize, u32)> = ranges.into_iter().collect();
        for (node, ordinal) in ranges {
            if seeded.contains(&node) {
                continue;
            }
            let Some(slot) = self.branch.slots.get_mut(node) else {
                continue;
            };
            let Ok(at) = usize::try_from(ordinal) else {
                continue;
            };
            let Some(Dep::Range {
                source, keys, seen, ..
            }) = slot.deps.targets.get(at)
            else {
                continue;
            };
            let old = before
                .iter()
                .find(|(written, _)| written == source)
                .map(|(_, rows)| rows.range_summary(&keys.low..=&keys.high));
            let now = self
                .branch
                .sources
                .get(*source)
                .map(|state| state.rows.range_summary(&keys.low..=&keys.high));
            if let (Some(Ok(old)), Some(Ok(now))) = (old, now)
                && old == *seen
                && let Some(Dep::Range { seen, .. }) =
                    Arc::make_mut(&mut slot.deps.targets).get_mut(at)
            {
                *seen = now;
                self.branch.scratch.refreshed.push(node);
            }
        }
    }
}
