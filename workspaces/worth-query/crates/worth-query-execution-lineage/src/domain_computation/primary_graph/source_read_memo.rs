//! Meter pointer-indexed memo entries before allocating their tree nodes.
use std::collections::BTreeMap;
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
use worth_relational::facade::transactions::RelationalExecutionDenialCause as Cause;

#[derive(Default)]
pub(super) struct SourceReadMemoBudget {
    bytes: u64,
    memory: Option<ExecutionMemoryReservation>,
}

impl SourceReadMemoBudget {
    pub(super) fn insert<K: Ord, V>(
        &mut self,
        memo: &mut BTreeMap<K, V>,
        key: K,
        value: V,
        execution: &ExecutionRequest<'_, '_>,
        accounted: bool,
    ) -> Result<(), Cause> {
        super::structural_walk::memory::grow_tree::<(K, V)>(
            &mut self.memory,
            &mut self.bytes,
            memo.len(),
            execution,
            accounted,
        )?;
        memo.insert(key, value);
        Ok(())
    }
}
