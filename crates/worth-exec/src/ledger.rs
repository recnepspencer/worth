//! What work spent: its total work, its critical path and its held bytes.

use crate::budget::ChargedBytes;

/// What work spent: the units and bytes of every accepted charge, and the
/// span, the units along the longest chain of charges that had to run one
/// after another.
///
/// Charges made by one piece of work, and operations it runs one after
/// another, add to both work and span. The pieces of one
/// [`map_ordered`](crate::Work::map_ordered) level, or the two sides of a
/// [`fork_join`](crate::Work::fork_join), add their work but only their
/// longest span. Both follow from the structure of the operations alone,
/// so under any [`ExecutionRequestPolicy`](crate::ExecutionRequestPolicy)
/// the ledger of an operation is the ledger a serial run of it would keep,
/// even on one core.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WorkLedger {
    work_units: u64,
    span_units: u64,
    charged_bytes: u64,
}

impl WorkLedger {
    /// The units of every accepted charge.
    pub const fn work_units(self) -> u64 {
        self.work_units
    }

    /// The units along the critical path: what the work would take with
    /// unboundedly many workers.
    pub const fn span_units(self) -> u64 {
        self.span_units
    }

    pub const fn charged_bytes(self) -> ChargedBytes {
        ChargedBytes::new(self.charged_bytes)
    }

    /// This ledger after one more charge, made after everything in it.
    pub(crate) fn plus(self, units: u64, bytes: ChargedBytes) -> Self {
        Self {
            work_units: self.work_units.saturating_add(units),
            span_units: self.span_units.saturating_add(units),
            charged_bytes: self.charged_bytes.saturating_add(bytes.get()),
        }
    }

    /// This ledger followed by `later`, which ran after all of it.
    pub(crate) fn then(self, later: Self) -> Self {
        Self {
            work_units: self.work_units.saturating_add(later.work_units),
            span_units: self.span_units.saturating_add(later.span_units),
            charged_bytes: self.charged_bytes.saturating_add(later.charged_bytes),
        }
    }

    /// This ledger beside `independent`, which depended on none of it.
    pub(crate) fn alongside(self, independent: Self) -> Self {
        Self {
            work_units: self.work_units.saturating_add(independent.work_units),
            span_units: self.span_units.max(independent.span_units),
            charged_bytes: self.charged_bytes.saturating_add(independent.charged_bytes),
        }
    }
}
