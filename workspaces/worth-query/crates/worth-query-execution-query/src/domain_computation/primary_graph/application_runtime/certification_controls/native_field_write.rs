//! Native Relational writer that is not Query, for subscription certification.
use crate::domain_computation::execution_runtime::product_world::publication_denial::WorthQueryProductPublicationOutcome as PublicationOutcome;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;

use std::collections::BTreeMap;

use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_installation::facade::{ApplicationScalarValueBinding, ApplicationSchema};
use worth_relational::facade::{
    identity::{EntityId, PartitionId},
    transactions::{
        AspectFieldPatch, EntityMutationIntent, MutationIntent, UpdateEntityFieldsIntent,
        WorkerIntentBatch,
    },
};
use worth_runtime_bridge::facade::RelationalBridgeRecordIdentityParts;

use super::WorthQueryPrimaryGraphApplicationRuntime;
use crate::basis::WorthQueryProductBranch;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema + 'static,
{
    /// Publishes one field value through an ordinary native Relational
    /// transaction on `branch`, bypassing every Query commit path.
    #[doc(hidden)]
    #[allow(clippy::too_many_arguments)]
    pub fn publish_native_field_write_for_test<Entity, Aspect, Field, Value>(
        &self,
        branch: WorthQueryProductBranch,
        record: RelationalBridgeRecordIdentityParts,
        field: Field,
        value: Value,
        request: &WorthQueryRequestScope,
    ) -> Result<(), worth_query_execution_contracts::facade::WorthQueryAdvancementDenial>
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
    {
        self.with_application_advancement(request, |phase| {
            let execution = execution_request_for(&phase, &self.runtime.product_runtime)?;
            let value = Field::Binding::encode(&value).expect("the native field value encodes");
            let entity_id = EntityId::new(
                PartitionId(record.partition_id()),
                record.local_slot(),
                record.generation(),
            );
            let selected = self
                .on_branch(branch)
                .select(&phase)
                .expect("the native writer branch remains admitted");
            let (_, product, _application_basis) = selected.into_parts();
            let graph = self
                .runtime
                .primary_graph()
                .expect("the application retains its primary graph");
            let handle = graph.integration_handle();
            let candidate = handle.with_query_runtime(&execution, |runtime, layout| {
                let locator = layout
                    .field_locator(field.entity(), field.aspect(), field.field())
                    .expect("the native field is installed")
                    .clone();
                let batch =
                    WorkerIntentBatch::new("native-field-write").push(MutationIntent::Entity(
                        EntityMutationIntent::UpdateFields(UpdateEntityFieldsIntent {
                            entity_id,
                            fields: AspectFieldPatch::from(BTreeMap::from([(locator, value)]))
                                .into(),
                        }),
                    ));
                let mut transaction = runtime
                    .begin_branch_transaction(
                        product.relational_basis(),
                        worth_relational::facade::mvcc::RelationalTransactionIntent::ordinary(),
                    )
                    .expect("the selected product basis admits the native transaction");
                transaction
                    .push_batch(
                        batch,
                        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                    )
                    .expect("the native field write stays within resource budgets");
                runtime
                    .prepare_branch_transaction(&execution, transaction)
                    .expect("the native field write prepares a Relational candidate")
            });
            let outcome = product
                .publication_binding()
                .prepare_relational_candidate(candidate, request, false)
                .expect("the native World publication prepares")
                .execute(execution);
            let Ok(PublicationOutcome::Performed(performed)) = outcome else {
                panic!("the native World publication must perform: {outcome:?}");
            };
            let published = performed.commit().basis().relational_basis().clone();
            drop(performed.consume());
            handle.with_runtime(&execution, |runtime| {
                let observation = published.observation();
                let head = observation
                    .commit_receipt()
                    .expect("the native publication has a canonical commit");
                runtime
                    .index_authority()
                    .verify_index_basis_for_commit(&execution, head)
                    .expect("the native publication refreshes its exact indexes");
            });
            Ok(())
        })?
    }
}
