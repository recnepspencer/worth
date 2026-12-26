//! A recorded dependency, and whether it still holds.

use std::sync::Arc;

use worth_id::{CommitSeq, RecoveryEpoch, Stamp};
use worth_ptree::{CountAndMaxStamp, RegionLaw};

use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::source::{SourceId, SourceState};
use crate::graph::Graph;
use crate::kernel::{still_holds, Check};
use crate::{Error, StoreFault};

/// Keep the three range keys out of every point dependency. Consecutive
/// evaluations over the same interval can share these immutable bounds.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RangeKeys<K> {
    pub(crate) low: K,
    pub(crate) high: K,
    pub(crate) part: Option<K>,
}

/// One read a node's last evaluation made.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Dep<K, G: RegionLaw> {
    Node {
        node: usize,
        seen: Stamp,
        tolerant: bool,
    },
    /// The row at `key`, stamped `seen` when read; `None` if absent.
    Row {
        source: usize,
        key: K,
        seen: Option<Stamp>,
    },
    /// The rows from `low` to `high`, summarized `seen` when read; of
    /// their produced keys, only those alike `part` when it is named.
    Range {
        source: usize,
        keys: Arc<RangeKeys<K>>,
        seen: CountAndMaxStamp,
    },
    /// Every row that lies in `region`, or comes to. A commit crossing it
    /// makes the reader recompute, so it carries nothing to compare.
    Region {
        source: usize,
        region: Arc<G::Region>,
    },
}

/// Whether a dependency still holds, or which node must settle first.
pub(crate) enum Holds {
    Yes,
    No,
    After(usize),
}

impl<K, G: RegionLaw> Dep<K, G> {
    /// The same read, without what it saw: two dependency lists with equal
    /// shapes need no reverse-index maintenance between them.
    pub(super) fn same_target(&self, other: &Self) -> bool
    where
        K: Eq,
    {
        match (self, other) {
            (
                Self::Node {
                    node: a,
                    tolerant: x,
                    ..
                },
                Self::Node {
                    node: b,
                    tolerant: y,
                    ..
                },
            ) => a == b && x == y,
            (
                Self::Row {
                    source: a, key: k, ..
                },
                Self::Row {
                    source: b, key: l, ..
                },
            ) => a == b && k == l,
            (
                Self::Range {
                    source: a, keys: x, ..
                },
                Self::Range {
                    source: b, keys: u, ..
                },
            ) => a == b && x == u,
            (
                Self::Region {
                    source: a,
                    region: x,
                },
                Self::Region {
                    source: b,
                    region: y,
                },
            ) => a == b && x == y,
            _ => false,
        }
    }
}

/// A stamp packed so that every real stamp is positive and order-preserving.
#[inline]
pub(super) fn pack(stamp: Stamp) -> u128 {
    ((u128::from(stamp.epoch().get()) << 64) | u128::from(stamp.seq().get())) + 1
}

/// The stamp [`pack`] packed.
#[inline]
pub(super) fn unpack(packed: u128) -> Stamp {
    let raw = packed - 1;
    // Each field is masked to its width first, so neither fallback is taken.
    let epoch = u32::try_from((raw >> 64) & u128::from(u32::MAX)).unwrap_or(u32::MAX);
    let seq = u64::try_from(raw & u128::from(u64::MAX)).unwrap_or(u64::MAX);
    Stamp::new(RecoveryEpoch::new(epoch), CommitSeq::new(seq))
}

fn pack_newest(stamp: Option<Stamp>) -> u128 {
    stamp.map_or(0, pack)
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// Whether `dep` still holds. A node dependency on a node that is not up
    /// to date answers only once that node settles. A row or range read
    /// that fails is the store's error, never a change or a missing row.
    pub(super) fn holds(
        &self,
        dep: &Dep<K, G>,
        wave: Option<&super::wave::Wave<'_, K, R>>,
        at: usize,
    ) -> Result<Holds, StoreFault<N::Error>> {
        let check = match dep {
            Dep::Node {
                node,
                seen,
                tolerant,
            } => {
                if self.branch.marks[*node] {
                    return Ok(Holds::After(*node));
                }
                Check::Node {
                    seen: pack(*seen),
                    now: pack(self.change_stamp(*node, *tolerant)),
                }
            }
            Dep::Row { source, key, seen } => Check::Row {
                seen: pack_newest(*seen),
                now: match wave.and_then(|cache| cache.get(at, *source, key)) {
                    Some((stamp, _)) => pack(stamp),
                    None => pack_newest(self.row_stamp(*source, key)?),
                },
            },
            // The commit that crosses it owes the reader a recomputation,
            // which is asked before any dependency.
            Dep::Region { .. } => return Ok(Holds::Yes),
            Dep::Range {
                source, keys, seen, ..
            } => {
                let now = self.range_summary(*source, &keys.low, &keys.high)?;
                Check::Range {
                    seen_count: seen.count(),
                    seen_newest: pack_newest(seen.max_stamp()),
                    count: now.count(),
                    newest: pack_newest(now.max_stamp()),
                }
            }
        };
        Ok(if still_holds(&check) {
            Holds::Yes
        } else {
            Holds::No
        })
    }

    /// The committed state of `source`. Sources are never removed, so a
    /// source a dependency or an admitted id names is always found.
    pub(crate) fn source_state(&self, source: usize) -> Result<&SourceState<K, R, N, G>, Error> {
        self.branch.sources.get(source).ok_or(Error::UnknownSource {
            source: SourceId::new(source),
        })
    }

    /// When `node`'s output last changed as an exact or tolerant reader
    /// sees it.
    pub(crate) fn change_stamp(&self, node: usize, tolerant: bool) -> Stamp {
        // Slots are vacated, never dropped, so every node a dependency names
        // has its stamps. Were they missing, reading them as changed now
        // would only make its readers evaluate again.
        let stamps = self.stamps(node);
        if tolerant {
            stamps.tolerant
        } else {
            stamps.exact
        }
    }

    /// The stamp of the row at `key` in the committed snapshot; `None` if
    /// it is absent.
    pub(crate) fn row_stamp(
        &self,
        source: usize,
        key: &K,
    ) -> Result<Option<Stamp>, StoreFault<N::Error>> {
        let state = self.source_state(source)?;
        let layout = state.layout;
        let entry = state
            .rows
            .get(&layout.entry(key))
            .map_err(StoreFault::Storage)?;
        Ok(entry.and_then(|row| layout.part(&row, key)))
    }

    /// A copy of the entry holding `key` in the committed snapshot; `None`
    /// if it holds no row for `key`.
    pub(crate) fn row_at(&self, source: usize, key: &K) -> Result<Option<R>, StoreFault<N::Error>> {
        let state = self.source_state(source)?;
        let layout = state.layout;
        let entry = state
            .rows
            .get(&layout.entry(key))
            .map_err(StoreFault::Storage)?;
        Ok(entry
            .filter(|row| layout.part(row, key).is_some())
            .map(|row| R::clone(&row)))
    }

    pub(crate) fn range_summary(
        &self,
        source: usize,
        low: &K,
        high: &K,
    ) -> Result<CountAndMaxStamp, StoreFault<N::Error>> {
        let rows = &self.source_state(source)?.rows;
        rows.range_summary(low..=high).map_err(StoreFault::Storage)
    }
}
