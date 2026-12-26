//! One read as a target's record names it and as the live graph does. A
//! record outlives node numbers, so it names an output by its target.
use super::persist::Read;
use super::state::DerivedState;
use crate::indexes::RowRegions;
use crate::rows::RowKey;
use std::sync::Arc;
use worth_signal::SettledRead;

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
            } => Some(Read::Range {
                low: *low,
                high: *high,
                part: *part,
                count: *count,
                newest: *newest,
            }),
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
            Read::Range {
                low,
                high,
                part,
                count,
                newest,
            } => Some(SettledRead::Range {
                source,
                low,
                high,
                part,
                count,
                newest,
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
