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
    fn empty() -> Self;
    fn entry(key: &K, value: &V) -> Self;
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

/// A value that records the commit that last wrote it.
// v2-guard: law-trait
pub trait Stamped {
    fn stamp(&self) -> Stamp;
}

impl Stamped for Stamp {
    fn stamp(&self) -> Stamp {
        *self
    }
}

/// The number of entries and the newest stamp among them, so a reader can
/// tell whether anything in a key range changed since a stamp it holds.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CountAndMaxStamp {
    count: u64,
    max_stamp: Option<u128>,
}

impl CountAndMaxStamp {
    /// A summary decoded from a page: `count` entries, the newest written
    /// at `max_stamp`.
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
                RecoveryEpoch::new((packed >> 64) as u32),
                CommitSeq::new(packed as u64),
            )
        })
    }
}

fn packed(stamp: Stamp) -> u128 {
    (u128::from(stamp.epoch().get()) << 64) | u128::from(stamp.seq().get())
}

impl<K, V: Stamped> Summary<K, V> for CountAndMaxStamp {
    fn empty() -> Self {
        Self::default()
    }

    fn entry(_: &K, value: &V) -> Self {
        Self {
            count: 1,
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
