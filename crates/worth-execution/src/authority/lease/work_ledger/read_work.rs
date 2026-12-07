//! Logical visits to graph read sources, independent of execution charges.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Counts of logical graph reads on a recorded call.
///
/// Repeated visits count again. The units describe reads at the graph source,
/// excluding internal tree comparisons for a keyed seek and physical I/O.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ReadWork {
    /// Keyed record probes, including misses.
    pub record_probes: u64,
    /// Candidate records enumerated by a scan, including rejected candidates.
    pub scan_entries: u64,
    /// Adjacency entries visited, including rejected edges.
    pub adjacency_entries: u64,
    /// Logical index probes and individual postings visited.
    pub index_entries: u64,
}

impl ReadWork {
    /// Total logical graph read units.
    pub const fn total(self) -> u64 {
        self.record_probes
            .saturating_add(self.scan_entries)
            .saturating_add(self.adjacency_entries)
            .saturating_add(self.index_entries)
    }

    pub(super) fn delta_since(self, earlier: Self) -> Self {
        Self {
            record_probes: self.record_probes.saturating_sub(earlier.record_probes),
            scan_entries: self.scan_entries.saturating_sub(earlier.scan_entries),
            adjacency_entries: self
                .adjacency_entries
                .saturating_sub(earlier.adjacency_entries),
            index_entries: self.index_entries.saturating_sub(earlier.index_entries),
        }
    }
}

/// The source of one logical read unit.
#[derive(Clone, Copy, Debug)]
pub enum ReadWorkKind {
    RecordProbe,
    ScanEntry,
    AdjacencyEntry,
    IndexEntry,
}

#[derive(Debug, Default)]
pub(super) struct ReadWorkCounters {
    record_probes: AtomicU64,
    scan_entries: AtomicU64,
    adjacency_entries: AtomicU64,
    index_entries: AtomicU64,
}

impl ReadWorkCounters {
    pub(super) fn record(&self, kind: ReadWorkKind) {
        let counter = match kind {
            ReadWorkKind::RecordProbe => &self.record_probes,
            ReadWorkKind::ScanEntry => &self.scan_entries,
            ReadWorkKind::AdjacencyEntry => &self.adjacency_entries,
            ReadWorkKind::IndexEntry => &self.index_entries,
        };
        counter.fetch_add(1, Relaxed);
    }

    pub(super) fn snapshot(&self) -> ReadWork {
        ReadWork {
            record_probes: self.record_probes.load(Relaxed),
            scan_entries: self.scan_entries.load(Relaxed),
            adjacency_entries: self.adjacency_entries.load(Relaxed),
            index_entries: self.index_entries.load(Relaxed),
        }
    }
}
