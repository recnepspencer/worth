//! What work spent: its total work, its critical path and its held bytes.

use crate::kernel::accrue;

/// What work spent: the units and bytes of every accepted charge, and the
/// span, the units along the longest chain of charges that had to run one
/// after another.
///
/// Charges made by one piece of work, and operations it runs one after
/// another, add to both work and span. The pieces of one
/// [`map_ordered`](crate::Work::map_ordered) level add their work but only their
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
    /// A speculative ranked window adds the longest accepted piece's span.
    pub const fn span_units(self) -> u64 {
        self.span_units
    }

    pub const fn charged_bytes(self) -> ChargedBytes {
        ChargedBytes::new(self.charged_bytes)
    }

    pub(crate) fn recorded(
        units: u64,
        span: u64,
        bytes: ChargedBytes,
    ) -> Result<Self, crate::Error> {
        if span > units {
            return Err(crate::Error::InvalidReading);
        }
        Ok(Self {
            work_units: units,
            span_units: span,
            charged_bytes: bytes.get(),
        })
    }

    pub(crate) fn peak(self, other: Self) -> Self {
        Self::default().plus(
            self.work_units.max(other.work_units),
            self.charged_bytes().max(other.charged_bytes()),
        )
    }

    /// This ledger after one more charge, made after everything in it.
    pub(crate) fn plus(self, units: u64, bytes: ChargedBytes) -> Self {
        Self {
            work_units: accrue(self.work_units, units),
            span_units: accrue(self.span_units, units),
            charged_bytes: accrue(self.charged_bytes, bytes.get()),
        }
    }

    /// This ledger followed by `later`, which ran after all of it.
    pub(crate) fn then(self, later: Self) -> Self {
        Self {
            work_units: accrue(self.work_units, later.work_units),
            span_units: accrue(self.span_units, later.span_units),
            charged_bytes: accrue(self.charged_bytes, later.charged_bytes),
        }
    }

    /// Debit a parallel piece immediately, adding only the part of its
    /// span beyond the longest sibling settled so far.
    pub(crate) fn add_piece(self, piece: Self, longest: &mut u64) -> Self {
        let (span_units, high) =
            crate::kernel::parallel_span(self.span_units, *longest, piece.span_units);
        *longest = high;
        Self {
            work_units: accrue(self.work_units, piece.work_units),
            span_units,
            charged_bytes: accrue(self.charged_bytes, piece.charged_bytes),
        }
    }
}

/// Memory a piece of work holds on to, as the work itself accounts it.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ChargedBytes(u64);

impl ChargedBytes {
    pub const ZERO: Self = Self(0);

    pub const fn new(bytes: u64) -> Self {
        Self(bytes)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}
