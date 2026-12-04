//! Pure post-commit currentness value & denial types.

pub mod diagnostic;
pub mod failure;

pub use diagnostic::RebaseVerificationReason;
pub use failure::RebaseVerificationFailure;

use worth_relational::facade::mvcc::CompanionPreflightStop;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OwnEffectOnReads(pub OwnEffect);

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum OwnEffect {
    Unmoved,
    Undecidable,
    Moved,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FactlessCurrentness {
    Current,
    Superseded,
    Undecidable,
}

impl OwnEffectOnReads {
    pub const NONE_ASKED: Self = Self(OwnEffect::Unmoved);

    pub const fn new(effect: OwnEffect) -> Self {
        Self(effect)
    }

    pub fn join(self, effect: OwnEffect) -> Self {
        Self(self.0.max(effect))
    }

    pub const fn at_own_publication(self, selected: bool) -> FactlessCurrentness {
        match (selected, self.0) {
            (true, OwnEffect::Unmoved) => FactlessCurrentness::Current,
            (true, OwnEffect::Undecidable) => FactlessCurrentness::Undecidable,
            (true, OwnEffect::Moved) | (false, _) => FactlessCurrentness::Superseded,
        }
    }
}

#[derive(Debug)]
pub enum PreparedRebaseDenial {
    Admission(CompanionPreflightStop),
    Retention(worth_query_execution_contracts::facade::StoreDenial),
    Temporary(std::collections::TryReserveError),
}

impl From<worth_query_execution_contracts::facade::StoreDenial> for PreparedRebaseDenial {
    fn from(denial: worth_query_execution_contracts::facade::StoreDenial) -> Self {
        Self::Retention(denial)
    }
}

impl From<worth_execution::ExecutionAllocationDenial> for PreparedRebaseDenial {
    fn from(denial: worth_execution::ExecutionAllocationDenial) -> Self {
        Self::Retention(denial.into())
    }
}

impl From<std::collections::TryReserveError> for PreparedRebaseDenial {
    fn from(denial: std::collections::TryReserveError) -> Self {
        Self::Temporary(denial)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FailedRebase {
    pub reason: RebaseVerificationFailure,
    pub own_effect: OwnEffectOnReads,
}

mod court_doors_for_test;
