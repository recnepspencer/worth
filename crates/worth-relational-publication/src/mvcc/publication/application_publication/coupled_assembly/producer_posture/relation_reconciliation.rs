//! Lower a complete relation replacement from the writer's predecessor custody.
use super::{checkpoint, contracts, RelationalCoupledProducerPosture, RequiredOutputPublication};
use contracts::identity::data::primitives::KindId;
use contracts::transactions::data::intents::mutation_intent::{
    DeleteRelationIntent, MutationIntent, RelationMutationIntent,
};
use contracts::transactions::data::primitives::WorkerIntentBatch;
use worth_execution::{ExecutionRequest, WorkCeilingDenial};

impl RelationalCoupledProducerPosture {
    /// Include retirement of the prior owned set in this writer's commands.
    /// Assembly admits the exact predecessor and validates the combined batch
    /// before it can publish. Fresh link effects populate the replacement set.
    /// Work is bounded by the predecessor's relation roster and declared kinds.
    #[doc(hidden)]
    pub fn replace_owned_relation_sets(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        kinds: &[KindId],
        batch: &mut WorkerIntentBatch,
    ) -> Result<(), WorkCeilingDenial> {
        let Self::Publication(RequiredOutputPublication::Preserve { predecessor, .. }) = self
        else {
            return Ok(());
        };
        if kinds.is_empty() {
            return Ok(());
        }
        let original = batch.intents.len();
        execution
            .run_native_with_checkpoint(|context| {
                for relation in &predecessor.origin.relations {
                    checkpoint(context, kinds.len() as u64 + 1)
                        .map_err(WorkCeilingDenial::Stopped)?;
                    if kinds.contains(&relation.kind) {
                        batch.intents.push(MutationIntent::Relation(
                            RelationMutationIntent::Delete(DeleteRelationIntent {
                                relation_id: relation.id,
                            }),
                        ));
                    }
                }
                Ok(())
            })
            .and_then(|(result, _)| result)
            .inspect_err(|_| batch.intents.truncate(original))
    }
}
