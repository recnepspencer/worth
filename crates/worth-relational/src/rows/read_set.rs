//! The base versions a draft read, paired at the writer fence with what the
//! head it lands on holds.

use std::cmp::Reverse;
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_id::Stamp;

use super::key::RowKey;
use super::read::RowCursor;
use super::space::{RangeStamp, RowSpace};
use crate::Error;

/// What a draft depended on.
#[derive(Clone, Debug, Default)]
pub(crate) struct ReadSet {
    /// Full table reads performed by draft queries, including empty scans.
    pub(crate) table_scans: u64,
    pub(crate) scanned_rows: u64,
    /// Positive decisions for the reply. Speculative forks start empty and
    /// contribute their evidence only when their reads are adopted.
    pub(crate) release: std::sync::OnceLock<Arc<worth_authz::DisclosureReads>>,
    /// Disclosure can change with time even if no row stamp moves.
    pub(crate) disclosure: bool,
    pub(crate) valid_until: Option<worth_value::Timestamp>,
    // Fanout fences arrive in entity order; reverse keys keep node inserts fast.
    pub(super) points: BTreeMap<Reverse<RowKey>, Option<Stamp>>,
    pub(super) ranges: BTreeMap<Reverse<(RowKey, RowKey)>, RangeStamp>,
}

/// One dependency, seen then and now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReadCheck {
    Point {
        seen: Option<Stamp>,
        now: Option<Stamp>,
    },
    Range {
        seen: RangeStamp,
        now: RangeStamp,
    },
}

impl ReadSet {
    pub(crate) fn is_empty(&self) -> bool {
        self.points.is_empty() && self.ranges.is_empty()
    }

    /// How many rows and ranges it names.
    pub(crate) fn named(&self) -> usize {
        self.points.len() + self.ranges.len()
    }

    /// One logarithmic lookup per dependency, regardless of prefix length.
    pub(crate) fn intersects(&self, writes: &BTreeSet<RowKey>, checks: &mut usize) -> bool {
        self.points.keys().any(|Reverse(key)| {
            *checks += 1;
            writes.contains(key)
        }) || self.ranges.keys().any(|Reverse((low, high))| {
            *checks += 1;
            low <= high && writes.range(*low..=*high).next().is_some()
        })
    }

    /// Every dependency paired with what `current` holds now.
    pub(crate) fn checks<'a>(
        &'a self,
        current: &'a RowSpace,
    ) -> impl Iterator<Item = Result<ReadCheck, Error>> + 'a {
        let points = self.points.iter().rev().map(|(Reverse(key), seen)| {
            Ok(ReadCheck::Point {
                seen: *seen,
                now: current.get(key)?.map(|row| row.stamp()),
            })
        });
        let ranges = self
            .ranges
            .iter()
            .rev()
            .map(|(Reverse((low, high)), seen)| {
                Ok(ReadCheck::Range {
                    seen: *seen,
                    now: current.range_stamp(&(*low..=*high))?,
                })
            });
        points.chain(ranges)
    }
}

/// The graph evaluates against authored rows. Its observations name
/// keys, while the writer's proof must always use pre-action versions.
pub(crate) struct SettlementReads<'a> {
    reads: &'a mut ReadSet,
    base: &'a RowSpace,
    fields: RowCursor<'a>,
    system: RowCursor<'a>,
    edges: RowCursor<'a>,
}

impl<'a> SettlementReads<'a> {
    pub(crate) fn new(reads: &'a mut ReadSet, base: &'a RowSpace) -> Self {
        Self {
            reads,
            base,
            fields: RowCursor::new(base),
            system: RowCursor::new(base),
            edges: RowCursor::new(base),
        }
    }

    pub(crate) fn point(&mut self, key: RowKey) -> Result<(), Error> {
        if let Entry::Vacant(entry) = self.reads.points.entry(Reverse(key)) {
            let cursor = if key.bundled() {
                &mut self.fields
            } else {
                &mut self.system
            };
            entry.insert(cursor.atom(&key)?.map(|row| row.stamp()));
        }
        Ok(())
    }

    pub(crate) fn range(&mut self, low: RowKey, high: RowKey) -> Result<(), Error> {
        if let Entry::Vacant(entry) = self.reads.ranges.entry(Reverse((low, high))) {
            let range = low..=high;
            let seen = match self.edges.adjacency(&range) {
                Some((stamp, _)) => stamp,
                None => self.base.range_stamp(&range)?,
            };
            entry.insert(seen);
        }
        Ok(())
    }
}
