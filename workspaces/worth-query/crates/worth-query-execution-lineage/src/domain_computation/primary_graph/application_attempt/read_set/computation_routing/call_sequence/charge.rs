//! Accounting and realized entity scope measured during an owner call.
use std::sync::Arc;
use worth_relational::facade::identity::EntityId;

/// The work one owner call charged and the entities it reached.
#[derive(Clone, Debug)]
pub struct ComputationCallCharge {
    pub(crate) accounting: Option<ComputationCallAccounting>,
    pub(crate) reached: Arc<[EntityId]>,
}

#[derive(Clone, Copy, Debug)]
pub struct ComputationCallAccounting {
    /// The remaining work the call needed at its start to pass every
    /// preflight it made.
    pub(crate) demand: usize,
    /// The work it consumed from the budget.
    pub(crate) consumed: usize,
}

impl ComputationCallCharge {
    /// The bytes retaining the charge holds beyond its inline size, or `None`
    /// when the count overflows.
    pub(crate) fn additional_bytes(&self) -> Option<u64> {
        let bytes = self.reached.len().checked_mul(size_of::<EntityId>())?;
        u64::try_from(bytes).ok()
    }
}

mod court_doors_for_test;
