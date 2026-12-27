//! One read as a target's record names it and as the live graph does. A
//! record outlives node numbers, so it names an output by its target.
use super::state::{DerivedState, Target};
use crate::regions::{RowRegion, RowRegions};
use crate::rows::RowKey;
use std::sync::Arc;
use worth_id::Stamp;
use worth_signal::SettledRead;

/// One read a settled node made. A row read names the logical row it
/// returned and its stamp then, `None` if absent; a read of another output
/// names that output's target and row, and the change stamp it saw; a
/// region read names what an index probe asked for, found or not. History
/// keeps one of these for every read of every commit, so the variant that
/// needs three keys holds them apart.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Read {
    Row {
        key: RowKey,
        seen: Option<Stamp>,
    },
    Output {
        target: Target,
        row: RowKey,
        seen: Stamp,
        tolerant: bool,
    },
    Range(Box<Scan>),
    Region {
        region: Arc<RowRegion>,
    },
}

/// A range read, naming the aspect it scanned if it scanned one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Scan {
    pub(super) low: RowKey,
    pub(super) high: RowKey,
    pub(super) part: Option<RowKey>,
    pub(super) count: u64,
    pub(super) newest: Option<Stamp>,
}

impl DerivedState {
    /// `read` for a record, unless it is of an output no target keeps.
    pub(super) fn recorded(&self, read: &SettledRead<RowKey, RowRegions>) -> Option<Read> {
        match read {
            SettledRead::Row { key, seen, .. } => Some(Read::Row {
                key: *key,
                seen: *seen,
            }),
            SettledRead::Range {
                low,
                high,
                part,
                count,
                newest,
                ..
            } => Some(Read::Range(Box::new(Scan {
                low: *low,
                high: *high,
                part: *part,
                count: *count,
                newest: *newest,
            }))),
            SettledRead::Region { region, .. } => Some(Read::Region {
                region: Arc::clone(region),
            }),
            SettledRead::Node {
                node,
                seen,
                tolerant,
            } => Some(Read::Output {
                target: self.target_of(*node)?,
                row: self.output_of(*node)?,
                seen: *seen,
                tolerant: *tolerant,
            }),
        }
    }

    /// `read` for the graph, unless no node computes the output it names.
    pub(super) fn reading(&self, read: &Read) -> Option<SettledRead<RowKey, RowRegions>> {
        let source = self.source;
        match *read {
            Read::Region { ref region } => Some(SettledRead::Region {
                source,
                region: Arc::clone(region),
            }),
            Read::Row { key, seen } => Some(SettledRead::Row { source, key, seen }),
            Read::Range(ref scan) => Some(SettledRead::Range {
                source,
                low: scan.low,
                high: scan.high,
                part: scan.part,
                count: scan.count,
                newest: scan.newest,
            }),
            Read::Output {
                target,
                seen,
                tolerant,
                ..
            } => Some(SettledRead::Node {
                node: self.node_of(target)?,
                seen,
                tolerant,
            }),
        }
    }
}
