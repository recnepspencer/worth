//! A recorded dependency, and whether it still holds.

use worth_id::{CommitSeq, RecoveryEpoch, Stamp};
use worth_ptree::{CountAndMaxStamp, NodeStore, Stamped};

use crate::graph::aspect::AspectMask;
use crate::graph::source::{SourceId, SourceState};
use crate::graph::Graph;
use crate::kernel::{still_holds, Check};
use crate::Error;

/// One read a node's last evaluation made.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Dep<K> {
    Node {
        node: usize,
        seen: Stamp,
        tolerant: bool,
    },
    Row {
        source: usize,
        key: K,
        aspects: AspectMask,
        read_at: Stamp,
        present: bool,
    },
    Range {
        source: usize,
        low: K,
        high: K,
        seen: CountAndMaxStamp,
    },
}

/// Whether a dependency still holds, or which node must settle first.
pub(crate) enum Holds {
    Yes,
    No,
    After(usize),
}

impl<K> Dep<K> {
    /// The same read, without what it saw: two dependency lists with equal
    /// shapes need no reverse-index maintenance between them.
    pub(crate) fn same_target(&self, other: &Self) -> bool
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
                    source: a,
                    key: k,
                    aspects: m,
                    ..
                },
                Self::Row {
                    source: b,
                    key: l,
                    aspects: n,
                    ..
                },
            ) => a == b && k == l && m == n,
            (
                Self::Range {
                    source: a,
                    low: x,
                    high: y,
                    ..
                },
                Self::Range {
                    source: b,
                    low: u,
                    high: v,
                    ..
                },
            ) => a == b && x == u && y == v,
            _ => false,
        }
    }
}

/// A stamp packed so that every real stamp is positive and order-preserving.
pub(crate) fn pack(stamp: Stamp) -> u128 {
    ((u128::from(stamp.epoch().get()) << 64) | u128::from(stamp.seq().get())) + 1
}

/// The stamp [`pack`] packed.
pub(crate) fn unpack(packed: u128) -> Stamp {
    let raw = packed - 1;
    // Each field is masked to its width first, so neither fallback is taken.
    let epoch = u32::try_from((raw >> 64) & u128::from(u32::MAX)).unwrap_or(u32::MAX);
    let seq = u64::try_from(raw & u128::from(u64::MAX)).unwrap_or(u64::MAX);
    Stamp::new(RecoveryEpoch::new(epoch), CommitSeq::new(seq))
}

fn pack_newest(stamp: Option<Stamp>) -> u128 {
    stamp.map_or(0, pack)
}

impl<K, V, R, N> Graph<K, V, R, N>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
    R: Stamped + Clone + PartialEq + Send + Sync,
    N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send> + Clone + Send + Sync,
{
    /// Whether `dep` still holds. A node dependency on a node that is not up
    /// to date answers only once that node settles. A row or range read
    /// that fails is the store's error, never a change or a missing row.
    pub(crate) fn holds(&self, dep: &Dep<K>) -> Result<Holds, Error<N::Error>> {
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
            Dep::Row {
                source,
                key,
                aspects,
                read_at,
                present,
            } => {
                let written = self.written_since(*source, key, *read_at)?;
                Check::Row {
                    consumed: aspects.bits(),
                    written: written.map_or(0, AspectMask::bits),
                    presence_changed: written.is_some() != *present,
                }
            }
            Dep::Range {
                source,
                low,
                high,
                seen,
            } => {
                let now = self.range_summary(*source, low, high)?;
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
    pub(crate) fn source_state(
        &self,
        source: usize,
    ) -> Result<&SourceState<K, R, N>, Error<N::Error>> {
        self.branch.sources.get(source).ok_or(Error::UnknownSource {
            source: SourceId::new(source),
        })
    }

    /// When `node`'s output last changed as an exact or tolerant reader
    /// sees it.
    pub(crate) fn change_stamp(&self, node: usize, tolerant: bool) -> Stamp {
        // Slots are vacated, never dropped, so every node a dependency names
        // has one. Were one missing, reading it as changed now would only
        // make its readers evaluate again.
        let Some(slot) = self.branch.slots.get(node) else {
            return self.branch.revision;
        };
        let stamps = slot.stamps;
        if tolerant {
            stamps.tolerant
        } else {
            stamps.exact
        }
    }

    /// `None` if the row at `key` is absent now; otherwise the aspects of
    /// it written after `read_at`.
    pub(crate) fn written_since(
        &self,
        source: usize,
        key: &K,
        read_at: Stamp,
    ) -> Result<Option<AspectMask>, Error<N::Error>> {
        let state = self.source_state(source)?;
        let Some(row) = state.rows.get(key).map_err(Error::SourceRead)? else {
            return Ok(None);
        };
        let stamp = row.stamp();
        if stamp <= read_at {
            return Ok(Some(AspectMask::EMPTY));
        }
        let written = match state.readers_of(key) {
            Some(readers) => readers.written_since(read_at, stamp),
            None => AspectMask::ALL,
        };
        Ok(Some(written))
    }

    /// A copy of the row at `key`, for a memo entry to compare later.
    pub(crate) fn row_at(&self, source: usize, key: &K) -> Result<Option<R>, Error<N::Error>> {
        let rows = &self.source_state(source)?.rows;
        let row = rows.get(key).map_err(Error::SourceRead)?;
        Ok(row.map(|row| R::clone(&row)))
    }

    pub(crate) fn range_summary(
        &self,
        source: usize,
        low: &K,
        high: &K,
    ) -> Result<CountAndMaxStamp, Error<N::Error>> {
        let rows = &self.source_state(source)?.rows;
        rows.range_summary(low..=high).map_err(Error::SourceRead)
    }

    /// `dep` observed again now, as if read without evaluating.
    pub(crate) fn reobserved(&self, dep: &Dep<K>) -> Result<Dep<K>, Error<N::Error>> {
        Ok(match dep {
            Dep::Node { node, tolerant, .. } => Dep::Node {
                node: *node,
                seen: self.change_stamp(*node, *tolerant),
                tolerant: *tolerant,
            },
            Dep::Row {
                source,
                key,
                aspects,
                ..
            } => Dep::Row {
                source: *source,
                key: key.clone(),
                aspects: *aspects,
                read_at: self.branch.revision,
                present: self
                    .source_state(*source)?
                    .rows
                    .get(key)
                    .map_err(Error::SourceRead)?
                    .is_some(),
            },
            Dep::Range {
                source, low, high, ..
            } => Dep::Range {
                source: *source,
                low: low.clone(),
                high: high.clone(),
                seen: self.range_summary(*source, low, high)?,
            },
        })
    }
}
