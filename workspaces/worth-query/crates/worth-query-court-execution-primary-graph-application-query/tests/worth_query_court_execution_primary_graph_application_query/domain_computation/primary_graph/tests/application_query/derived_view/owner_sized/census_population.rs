//! Real accounts and owner edges for the retained membership census.

use worth_execution::ExecutionRequest;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::{
    authorization_world_installation::AuthorizationWorld,
    product_publication::publish_relational_mutation,
};
use worth_relational::facade::identity::{EntityId, KindId, PartitionId};
use worth_relational::facade::symbols::ClientKey;
use worth_relational::facade::transactions::{
    AspectFieldPatch, CreateIntent, CreatedEntityRef, EntityReference, EntitySpec, MutationIntent,
    RelationSpec, WorkerIntentBatch,
};

pub(super) fn add_members(
    execution: &ExecutionRequest<'_, '_>,
    world: &AuthorizationWorld,
    owner: EntityId,
    owner_relation: KindId,
    account_kind: KindId,
    account_fields: impl Fn(&String) -> AspectFieldPatch,
) {
    let partition_id = PartitionId::main();
    let mut batch = WorkerIntentBatch::new("retained-owner-census");
    for index in 0..99 {
        let label = format!("census-{index}");
        let client_key = ClientKey::raw(label.clone());
        let fields = account_fields(&label);
        batch = batch
            .push(MutationIntent::Create(CreateIntent::Entity(EntitySpec {
                partition_id,
                kind_id: account_kind,
                client_key: client_key.clone(),
                fields,
            })))
            .push(MutationIntent::Create(CreateIntent::Relation(
                RelationSpec {
                    partition_id,
                    kind_id: owner_relation,
                    client_key: ClientKey::raw(format!("owner-census-{index}")),
                    source: EntityReference::Existing(owner),
                    target: EntityReference::Created(CreatedEntityRef {
                        partition_id,
                        kind_id: account_kind,
                        client_key,
                    }),
                    fields: AspectFieldPatch::default(),
                },
            )));
    }
    publish_relational_mutation(execution, world, batch);
}
