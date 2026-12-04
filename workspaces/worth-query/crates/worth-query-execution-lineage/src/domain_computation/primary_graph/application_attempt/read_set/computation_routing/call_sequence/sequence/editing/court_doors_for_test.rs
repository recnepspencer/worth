//! Sealed test doors over this module's private members.
use super::*;
use worth_query_execution_contracts::facade::CallSequenceDenial;

impl ComputationCallSequence {
    #[doc(hidden)]
    pub fn edited_for_test<'a>(
        self: &Arc<Self>,
        transition: &CallShapeTransition,
        changes: impl Iterator<Item = (ComputationRead, &'a ComputationCallCharge, Option<u64>)>,
        execution: &QueryRequestExecution<'_>,
    ) -> Result<Arc<Self>, CallSequenceDenial> {
        Self::edited(self, transition, changes, execution)
    }
}

impl ComputationCallSequence {
    #[doc(hidden)]
    pub fn patched_for_test<'a>(
        self: &Arc<Self>,
        changes: impl Iterator<Item = (ComputationRead, &'a ComputationCallCharge, Option<u64>)>,
        execution: &QueryRequestExecution<'_>,
    ) -> Result<Arc<Self>, CallSequenceDenial> {
        Self::patched(self, changes, execution)
    }
}
