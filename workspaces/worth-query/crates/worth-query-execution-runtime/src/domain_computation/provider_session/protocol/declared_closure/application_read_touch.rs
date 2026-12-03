//! The installed operation's read, touch and read/touch overlap contracts,
//! shared with its compiled contracts instead of copied into every plan.
//!
//! Each warm commit builds a provider plan, and the plan, its declarations and
//! the invariant candidate material each held their own deep copy of these
//! three immutable installed contracts. They now share the compiled contracts'
//! `Arc`. Equality is exactly the equality of the three contracts, as it was
//! when the plan owned copies; the other compiled contract members never take
//! part in plan equality.
use std::sync::Arc;
use worth_query_installation::facade::{
    WorthQueryCompiledApplicationOperationContracts, WorthQueryOperationGraphReadContract,
    WorthQueryOperationReadTouchOverlapIndex, WorthQueryOperationTouchContract,
};

#[derive(Clone, Debug)]
pub struct WorthQueryApplicationReadTouchContracts {
    contracts: Arc<WorthQueryCompiledApplicationOperationContracts>,
}

impl WorthQueryApplicationReadTouchContracts {
    pub fn new(contracts: Arc<WorthQueryCompiledApplicationOperationContracts>) -> Self {
        Self { contracts }
    }

    pub fn graph_reads(&self) -> &WorthQueryOperationGraphReadContract {
        self.contracts.graph_reads()
    }

    pub fn touches(&self) -> &WorthQueryOperationTouchContract {
        self.contracts.publication_touches()
    }

    pub fn read_touch_overlap(&self) -> &WorthQueryOperationReadTouchOverlapIndex {
        self.contracts.read_touch_overlap()
    }

    /// The compiled contracts these three are read from.
    pub fn shared(&self) -> &Arc<WorthQueryCompiledApplicationOperationContracts> {
        &self.contracts
    }
}

impl PartialEq for WorthQueryApplicationReadTouchContracts {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.contracts, &other.contracts)
            || (self.graph_reads() == other.graph_reads()
                && self.touches() == other.touches()
                && self.read_touch_overlap() == other.read_touch_overlap())
    }
}

impl Eq for WorthQueryApplicationReadTouchContracts {}
