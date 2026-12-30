//! Monoidal summaries a tree keeps for every node.

use worth_id::{CommitSeq, RecoveryEpoch, Stamp};

use crate::kernel::{count_sum, stamp_max};

/// What a tree knows about every subtree without reading it.
///
/// `combine` must be associative with `empty` as its identity, so that a
/// node's summary is the fold of its entries in key order whatever shape the
/// tree takes.
// v2-guard: law-trait
pub trait Summary<K, V>: Clone {
    /// Pass the original summaries to the rebuild methods on split or merge.
    const REUSE_RUNS: bool = false;

    fn empty() -> Self;
    fn entry(key: &K, value: &V) -> Self;
    /// Equivalent to folding the entries of a sorted leaf in key order.
    fn leaf(entries: &[(K, V)]) -> Self {
        entries.iter().fold(Self::empty(), |sum, (key, value)| {
            sum.combine(&Self::entry(key, value))
        })
    }

    /// Rebuild a leaf, optionally reusing work from the nodes being replaced.
    /// The answer must agree with `leaf` even when no previous node is available.
    fn rebuild_leaf(entries: &[(K, V)], _previous: &[Self]) -> Self {
        Self::leaf(entries)
    }

    /// Fold child summaries in order, with the same optional reuse as a leaf.
    fn rebuild_branch<'a>(children: impl Iterator<Item = &'a Self>, _previous: &[Self]) -> Self
    where
        Self: 'a,
    {
        children.fold(Self::empty(), |sum, child| sum.combine(child))
    }

    /// This summary followed by `right`.
    fn combine(&self, right: &Self) -> Self;
}

/// The number of entries.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Count(u64);

impl Count {
    pub const fn new(count: u64) -> Self {
        Self(count)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

impl<K, V> Summary<K, V> for Count {
    fn empty() -> Self {
        Self(0)
    }

    fn entry(_: &K, _: &V) -> Self {
        Self(1)
    }

    fn combine(&self, right: &Self) -> Self {
        Self(count_sum(self.0, right.0))
    }
}

/// A value that records the commit that last wrote it, and how many
/// logical rows it holds.
// v2-guard: law-trait
pub trait Stamped {
    /// The newest commit that wrote any part of the value: a rewrite that
    /// only removes a part still moves it.
    fn stamp(&self) -> Stamp;

    /// How many logical rows the value holds: one for a plain row, at
    /// least one for any value a tree stores.
    fn atoms(&self) -> u64 {
        1
    }
}

impl Stamped for Stamp {
    fn stamp(&self) -> Stamp {
        *self
    }
}

/// The number of logical rows ([`Stamped::atoms`] of every entry) and the
/// newest stamp among the entries, so a reader can tell whether anything
/// in a key range changed since a stamp it holds.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CountAndMaxStamp {
    count: u64,
    max_stamp: Option<u128>,
}

impl CountAndMaxStamp {
    /// A summary decoded from a page: `count` rows, the newest written at
    /// `max_stamp`.
    pub fn new(count: u64, max_stamp: Option<Stamp>) -> Self {
        Self {
            count,
            max_stamp: max_stamp.map(packed),
        }
    }

    pub const fn count(self) -> u64 {
        self.count
    }

    pub fn max_stamp(self) -> Option<Stamp> {
        self.max_stamp.map(|packed| {
            Stamp::new(
                RecoveryEpoch::new(packed_epoch(packed)),
                CommitSeq::new(packed_seq(packed)),
            )
        })
    }
}

fn packed(stamp: Stamp) -> u128 {
    (u128::from(stamp.epoch().get()) << 64) | u128::from(stamp.seq().get())
}

/// The commit sequence [`packed`] put in the low 64 bits.
fn packed_seq(packed: u128) -> u64 {
    let [s0, s1, s2, s3, s4, s5, s6, s7, ..] = packed.to_le_bytes();
    u64::from_le_bytes([s0, s1, s2, s3, s4, s5, s6, s7])
}

/// The recovery epoch [`packed`] put in bits 64..96.
fn packed_epoch(packed: u128) -> u32 {
    let [.., e0, e1, e2, e3, _, _, _, _] = packed.to_le_bytes();
    u32::from_le_bytes([e0, e1, e2, e3])
}

impl<K, V: Stamped> Summary<K, V> for CountAndMaxStamp {
    fn empty() -> Self {
        Self::default()
    }

    fn entry(_: &K, value: &V) -> Self {
        Self {
            count: value.atoms(),
            max_stamp: Some(packed(value.stamp())),
        }
    }

    fn combine(&self, right: &Self) -> Self {
        Self {
            count: count_sum(self.count, right.count),
            max_stamp: stamp_max(self.max_stamp, right.max_stamp),
        }
    }
}
