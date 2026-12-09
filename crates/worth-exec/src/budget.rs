//! What a request may run on and spend.

use std::num::NonZeroUsize;

use crate::kernel;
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
            work_units: kernel::tighter(self.work_units, ceilings.work_units),
            charged_bytes: kernel::tighter(self.charged_bytes, ceilings.charged_bytes),
        }
    }

    /// A nested scope bounded by `ceilings` inside this one, which has
    /// `left` to spend: the scope's static ceilings, this budget narrowed,
    /// and its balance, `left` narrowed the same way. The ceilings never
    /// depend on `left`.
    pub(crate) fn open_scope(self, left: Self, ceilings: Self) -> (Self, Self) {
        let (work_units, work_left) =
            kernel::open_scope(self.work_units, left.work_units, ceilings.work_units);
        let (charged_bytes, bytes_left) = kernel::open_scope(
            self.charged_bytes,
            left.charged_bytes,
            ceilings.charged_bytes,
        );
        let scope = Self {
            work_units,
            charged_bytes,
        };
        let left = Self {
            work_units: work_left,
            charged_bytes: bytes_left,
        };
        (scope, left)
    }

    /// What is left of this budget after `spent`.
    pub(crate) fn after(self, spent: WorkLedger) -> Self {
        Self {
            work_units: kernel::left_after(self.work_units, spent.work_units()),
            charged_bytes: kernel::left_after(self.charged_bytes, spent.charged_bytes().get()),
        }
    }

    /// Whether `spent` fits within this budget.
    pub(crate) fn admits(self, spent: WorkLedger) -> bool {
        kernel::fits(self.work_units, spent.work_units())
            && kernel::fits(self.charged_bytes, spent.charged_bytes().get())
    }

    /// The ceiling `units` and `bytes` more on top of `held` would pass, the
    /// work ceiling first, decided on exact sums that never wrap.
    pub(crate) fn passed(
        self,
        held: WorkLedger,
        units: u64,
        bytes: ChargedBytes,
    ) -> Option<Passed> {
        if !kernel::fits_more(self.work_units, held.work_units(), units) {
            Some(Passed::Work)
        } else if !kernel::fits_more(self.charged_bytes, held.charged_bytes().get(), bytes.get()) {
            Some(Passed::Bytes)
        } else {
            None
        }
    }
}

/// Which ceiling a charge would pass.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Passed {
    Work,
    Bytes,
}
