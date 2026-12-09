//! What a request may run on and spend.

use std::num::NonZeroUsize;

use crate::ledger::WorkLedger;

/// How a request may use threads. The answer never depends on it: every
/// [`Work`](crate::Work) operation is bit-identical under both.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExecutionRequestPolicy {
    /// Run on the calling thread.
    Serial,
    /// Run on up to this many threads.
    Automatic(NonZeroUsize),
}

impl ExecutionRequestPolicy {
    /// The most threads the request may use.
    pub const fn max_workers(self) -> NonZeroUsize {
        match self {
            Self::Serial => NonZeroUsize::MIN,
            Self::Automatic(workers) => workers,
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

/// Optional ceilings on work units and charged bytes. A missing ceiling still
/// accounts, without a limit.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ExecutionBudget {
    work_units: Option<u64>,
    charged_bytes: Option<u64>,
}

impl ExecutionBudget {
    /// A budget with no ceilings.
    pub const UNLIMITED: Self = Self {
        work_units: None,
        charged_bytes: None,
    };

    pub const fn new(work_units: Option<u64>, charged_bytes: Option<ChargedBytes>) -> Self {
        let charged_bytes = match charged_bytes {
            Some(bytes) => Some(bytes.get()),
            None => None,
        };
        Self {
            work_units,
            charged_bytes,
        }
    }

    pub const fn work_units(self) -> Option<u64> {
        self.work_units
    }

    pub const fn charged_bytes(self) -> Option<ChargedBytes> {
        match self.charged_bytes {
            Some(bytes) => Some(ChargedBytes(bytes)),
            None => None,
        }
    }

    /// The tighter of this budget and `ceilings`, ceiling by ceiling: what a
    /// nested scope bounded by `ceilings` may spend of a request bounded by
    /// this budget. A ceiling missing from one side is the other's.
    #[must_use]
    pub const fn narrow(self, ceilings: Self) -> Self {
        Self {
            work_units: tighter(self.work_units, ceilings.work_units),
            charged_bytes: tighter(self.charged_bytes, ceilings.charged_bytes),
        }
    }

    /// What is left of this budget after `spent`.
    pub(crate) fn after(self, spent: WorkLedger) -> Self {
        Self {
            work_units: self
                .work_units
                .map(|ceiling| ceiling.saturating_sub(spent.work_units())),
            charged_bytes: self
                .charged_bytes
                .map(|ceiling| ceiling.saturating_sub(spent.charged_bytes().get())),
        }
    }

    /// Whether `spent` fits within this budget.
    pub(crate) fn admits(self, spent: WorkLedger) -> bool {
        self.work_units
            .is_none_or(|ceiling| spent.work_units() <= ceiling)
            && self
                .charged_bytes
                .is_none_or(|ceiling| spent.charged_bytes().get() <= ceiling)
    }
}

/// The lower of two optional ceilings; a missing one bounds nothing.
const fn tighter(left: Option<u64>, right: Option<u64>) -> Option<u64> {
    match (left, right) {
        (Some(left), Some(right)) if right < left => Some(right),
        (Some(ceiling), _) | (None, Some(ceiling)) => Some(ceiling),
        (None, None) => None,
    }
}
