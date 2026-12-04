//! One independently owned transaction payload for its entire admitted lifetime.
use super::BranchBoundTransactionState;

pub(super) trait BoundTransactionBacking: std::fmt::Debug + Send + Sync {
    fn state(&self) -> &BranchBoundTransactionState;
    fn state_mut(&mut self) -> &mut BranchBoundTransactionState;
    fn into_state(self: Box<Self>) -> BranchBoundTransactionState;
}

impl BoundTransactionBacking for BranchBoundTransactionState {
    fn state(&self) -> &BranchBoundTransactionState {
        self
    }

    fn state_mut(&mut self) -> &mut BranchBoundTransactionState {
        self
    }

    fn into_state(self: Box<Self>) -> BranchBoundTransactionState {
        *self
    }
}
