use std::collections::BTreeSet;
use std::sync::{Mutex, OnceLock};
use worth_id::Stamp;
use worth_ptree::RegionLaw;

use super::bounds::{GraphKey, GraphRow, GraphStore};
use super::source::{SourceId, SourceState};

/// Observations that do not appear in recorded dependencies. Only
/// speculative waves need to isolate these from the host.
pub(super) struct Speculation<K> {
    pub(super) missing: Mutex<BTreeSet<(K, super::NodeId)>>,
    pub(super) blocked: OnceLock<()>,
}

impl<K> Speculation<K> {
    pub(super) fn new() -> Self {
        Self {
            missing: Mutex::new(BTreeSet::new()),
            blocked: OnceLock::new(),
        }
    }
}

/// A bounded sample shared by one immutable evaluation wave. Readers
/// often reach the same parent at the same operand position. Only a
/// resident row can populate a cell, never a pending or produced result.
pub(super) struct Wave<'g, K, R> {
    pub(super) speculation: Option<&'g Speculation<K>>,
    points: [OnceLock<(usize, K, Stamp, &'g R)>; 8],
}

/// How one evaluation reaches its wave's sample: what the wave holds at an
/// operand position for a key, or, given the key of the entry holding it,
/// what the source lends to be kept there. A wave shares borrows of the
/// graph, so its type is tied to the graph's own lifetime. The closure keeps
/// that out of the reads, which end with the piece of work they charge.
pub(super) type Lend<'e, K, R> =
    dyn Fn(usize, SourceId, &K, Option<&K>) -> Option<(Stamp, &'e R)> + 'e;

impl<'g, K: Eq, R> Wave<'g, K, R> {
    pub(super) fn new() -> Self {
        Self {
            speculation: None,
            points: [const { OnceLock::new() }; 8],
        }
    }

    pub(super) fn get(&self, at: usize, source: usize, key: &K) -> Option<(Stamp, &'g R)> {
        let (id, stored, stamp, row) = self.points.get(at)?.get()?;
        (*id == source && stored == key).then_some((*stamp, *row))
    }
}

impl<'g, K: GraphKey, R: GraphRow> Wave<'g, K, R> {
    /// Called only after producer lookup has ruled out a shadowing node.
    pub(super) fn sample<N: GraphStore<K, R>, G: RegionLaw>(
        &self,
        at: usize,
        source: usize,
        key: &K,
        physical: &K,
        state: &'g SourceState<K, R, N, G>,
    ) -> Option<(Stamp, &'g R)> {
        let cell = self.points.get(at)?;
        if cell.get().is_some() {
            return None;
        }
        let [(_, row)] = state
            .rows
            .range_cursor()
            .resident(&(physical.clone()..=physical.clone()))?
        else {
            return None;
        };
        let stamp = state.layout.part(row, key)?;
        cell.get_or_init(|| (source, key.clone(), stamp, row));
        Some((stamp, row))
    }
}
