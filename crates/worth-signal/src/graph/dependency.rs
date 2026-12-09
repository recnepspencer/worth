//! A recorded dependency, and whether it still holds.

use worth_id::{CommitSeq, RecoveryEpoch, Stamp};
use worth_ptree::CountAndMaxStamp;

use crate::graph::aspect::AspectMask;
use crate::graph::Graph;
use crate::kernel::{still_holds, Check};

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
    Stamp::new(
        RecoveryEpoch::new((raw >> 64) as u32),
        CommitSeq::new(raw as u64),
    )
}

fn pack_newest(stamp: Option<Stamp>) -> u128 {
    stamp.map_or(0, pack)
}

impl<K: Ord + Clone + Send + Sync, V: Clone + PartialEq + Send + Sync> Graph<K, V> {
    /// Whether `dep` still holds. A node dependency on a node that is not up
    /// to date answers only once that node settles.
    pub(crate) fn holds(&self, dep: &Dep<K>) -> Holds {
        let check = match dep {
            Dep::Node {
                node,
                seen,
                tolerant,
            } => {
                if self.marks[*node] {
                    return Holds::After(*node);
                }
                let stamps = self.nodes[*node].stamps;
                let now = if *tolerant {
                    stamps.tolerant
                } else {
                    stamps.exact
                };
                Check::Node {
                    seen: pack(*seen),
                    now: pack(now),
                }
            }
            Dep::Row {
                source,
                key,
                aspects,
                read_at,
                present,
            } => {
                let Ok(row) = self.sources[*source].rows.get(key);
                Check::Row {
                    consumed: aspects.bits(),
                    written: row
                        .as_ref()
                        .map_or(0, |row| row.written_since(*read_at).bits()),
                    presence_changed: row.is_some() != *present,
                }
            }
            Dep::Range {
                source,
                low,
                high,
                seen,
            } => {
                let Ok(now) = self.sources[*source].rows.range_summary(low..=high);
                Check::Range {
                    seen_count: seen.count(),
                    seen_newest: pack_newest(seen.max_stamp()),
                    count: now.count(),
                    newest: pack_newest(now.max_stamp()),
                }
            }
        };
        if still_holds(&check) {
            Holds::Yes
        } else {
            Holds::No
        }
    }

    /// `dep` observed again now, as if read without evaluating.
    pub(crate) fn reobserved(&self, dep: &Dep<K>) -> Dep<K> {
        match dep {
            Dep::Node { node, tolerant, .. } => {
                let stamps = self.nodes[*node].stamps;
                let seen = if *tolerant {
                    stamps.tolerant
                } else {
                    stamps.exact
                };
                Dep::Node {
                    node: *node,
                    seen,
                    tolerant: *tolerant,
                }
            }
            Dep::Row {
                source,
                key,
                aspects,
                ..
            } => Dep::Row {
                source: *source,
                key: key.clone(),
                aspects: *aspects,
                read_at: self.revision,
                present: matches!(self.sources[*source].rows.get(key), Ok(Some(_))),
            },
            Dep::Range {
                source, low, high, ..
            } => Dep::Range {
                source: *source,
                low: low.clone(),
                high: high.clone(),
                seen: {
                    let Ok(seen) = self.sources[*source].rows.range_summary(low..=high);
                    seen
                },
            },
        }
    }
}
