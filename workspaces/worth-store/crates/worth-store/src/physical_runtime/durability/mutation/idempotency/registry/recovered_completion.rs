use super::{
    PhysicalMutationIdempotencyBindingState as Binding, PhysicalMutationIdempotencyRegistry,
    PhysicalMutationTerminalizationDenial as Denial,
};
use crate::physical_runtime::{
    durability::PersistedPhysicalMutationAttemptBinding, CompletedPhysicalMutationFact,
};
use std::sync::Arc;

impl PhysicalMutationIdempotencyRegistry {
    /// A selector fallback can redo a mutation already covered by the durable
    /// idempotency checkpoint. Keep its terminal evidence (or its expiration).
    pub(in crate::physical_runtime::durability) fn settle_recovered_completion(
        &mut self,
        binding: &PersistedPhysicalMutationAttemptBinding,
        fact: Arc<CompletedPhysicalMutationFact>,
        checkpoint_cutoff: Option<u64>,
    ) -> Result<(), Denial> {
        let compacted = checkpoint_cutoff
            .is_some_and(|cutoff| binding.member().lsn_range().end_exclusive().get() <= cutoff);
        match self.bindings.get(&binding.idempotency_identity()) {
            Some(Binding::WalBound { persisted, .. }) if persisted == binding => {
                self.record_completed(fact)
            }
            Some(Binding::Terminal { fate, .. })
                if compacted && fate.matches_recovered_completion(binding, &fact) =>
            {
                Ok(())
            }
            None if compacted => Ok(()),
            Some(
                Binding::Unsealed(_)
                | Binding::GroupSealed { .. }
                | Binding::RebuiltUnresolved { .. },
            ) => Err(Denial::CompletionBeforeWalBinding),
            Some(Binding::Terminal { .. } | Binding::WalBound { .. }) | None => {
                Err(Denial::BindingMismatch)
            }
        }
    }
}
