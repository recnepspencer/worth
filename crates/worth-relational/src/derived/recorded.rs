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
        observed: bool,
    },
    Range(Scan),
    Region {
        region: Arc<RowRegion>,
    },
}

/// A range read, naming the aspect it scanned if it scanned one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Scan {
    pub(super) keys: Arc<worth_signal::RangeKeys<RowKey>>,
    pub(super) count: u64,
    pub(super) newest: Option<Stamp>,
}

impl DerivedState {
    /// Retained selections can have a live graph without a paged head.
    pub(crate) fn visit_reads(
        &self,
        target: Target,
        mut visit: impl FnMut(&Read) -> Result<(), crate::Error>,
    ) -> Result<(), crate::Error> {
        let node = self
            .node_of(target)
            .ok_or(crate::Error::Corrupt("missing settled reader"))?;
        for read in self.graph.recorded_reads(node).map_err(super::signal)? {
            visit(
                &self
                    .recorded(&read)
                    .ok_or(crate::Error::Corrupt("missing settled input"))?,
            )?;
        }
        Ok(())
    }

    /// `read` for a record, unless it is of an output no target keeps.
    pub(super) fn recorded(&self, read: &SettledRead<RowKey, RowRegions>) -> Option<Read> {
        match read {
            SettledRead::Row { key, seen, .. } => Some(Read::Row {
                key: *key,
                seen: *seen,
            }),
            SettledRead::Range {
                keys,
                count,
                newest,
                ..
            } => Some(Read::Range(Scan {
                keys: keys.clone(),
                count: *count,
                newest: *newest,
            })),
            SettledRead::Region { region, .. } => Some(Read::Region {
                region: Arc::clone(region),
            }),
            SettledRead::Node {
                node,
                seen,
                observed,
            } => Some(Read::Output {
                target: self.target_of(*node)?,
                row: self.output_of(*node)?,
                seen: *seen,
                observed: *observed,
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
                keys: scan.keys.clone(),
                count: scan.count,
                newest: scan.newest,
            }),
            Read::Output {
                target,
                seen,
                observed,
                ..
            } => Some(SettledRead::Node {
                node: self.node_of(target)?,
                seen,
                observed,
            }),
        }
    }
}
