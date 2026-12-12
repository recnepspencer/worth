use std::sync::OnceLock;
use worth_id::Stamp;

use super::bounds::{GraphKey, GraphRow, GraphStore};
use super::source::SourceState;

/// A bounded sample shared by one immutable evaluation wave. Readers
/// often reach the same parent at the same operand position. Only a
/// resident row can populate a cell, never a pending or produced result.
pub(super) struct Wave<'g, K, R> {
    points: [OnceLock<(usize, K, Stamp, &'g R)>; 8],
}

impl<K: Eq, R> Wave<'_, K, R> {
    pub(super) fn new() -> Self {
        Self {
            points: [const { OnceLock::new() }; 8],
        }
    }

    pub(super) fn get(&self, at: usize, source: usize, key: &K) -> Option<(Stamp, &R)> {
        let (id, stored, stamp, row) = self.points.get(at)?.get()?;
        (*id == source && stored == key).then_some((*stamp, *row))
    }
}

impl<'g, K: GraphKey, R: GraphRow> Wave<'g, K, R> {
    /// Called only after producer lookup has ruled out a shadowing node.
    pub(super) fn sample<N: GraphStore<K, R>>(
        &self,
        at: usize,
        source: usize,
        key: &K,
        physical: &K,
        state: &'g SourceState<K, R, N>,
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
