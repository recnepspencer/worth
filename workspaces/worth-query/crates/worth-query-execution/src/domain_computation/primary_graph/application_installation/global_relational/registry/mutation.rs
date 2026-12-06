//! Lower registry records and their enrollment into one Native intent batch.
use super::{contract::RegistryContract, GlobalQueryDenial, WorthQueryPrincipalRegistryRefusal};
use std::collections::BTreeMap;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{AspectFieldLocator, AspectValue};
use worth_relational::facade::{
    identity::{EntityId, KindId, PartitionId},
    indexes::{BoundedEntityFieldSelectedLookup, BoundedIndexParityMode},
    transactions::{
        AspectFieldPatch, CreateIntent, CreatedEntityRef, EntityMutationIntent, EntityReference,
        EntitySpec, MutationIntent, RelationSpec, UpdateEntityFieldsIntent, WorkerIntentBatch,
    },
};
use worth_runtime_world::facade::GlobalRelationalRead;

impl RegistryContract<'_> {
    pub(super) fn require_fresh_principal(
        &self,
        request: &ExecutionRequest<'_, '_>,
        selected: &GlobalRelationalRead<'_>,
        identity: &AspectValue,
    ) -> Result<(), GlobalQueryDenial> {
        use GlobalQueryDenial as Denial;
        selected.ensure_field_index(
            self.principal_index,
            crate::domain_computation::primary_graph::index_maintenance_budget::ordinary_index_maintenance_budget(),
            request,
        ).map_err(Denial::Index)?;
        let found = selected
            .lookup_field(
                BoundedEntityFieldSelectedLookup::new(
                    selected.visibility(),
                    self.principal_index,
                    self.binding.principal_kind,
                    self.binding.principal_identity_locator(),
                    identity,
                    1,
                ),
                BoundedIndexParityMode::Production,
                request,
            )
            .map_err(|cause| Denial::Lookup(cause.kind()))?;
        if found.overflowed() || !found.candidate_entity_ids().is_empty() {
            return Err(Denial::Registry(
                WorthQueryPrincipalRegistryRefusal::PrincipalIdentityTaken,
            ));
        }
        Ok(())
    }

    pub(super) fn onboard(
        &self,
        batch: WorkerIntentBatch,
        key: String,
        external: AspectValue,
        identity: AspectValue,
        directory: EntityId,
    ) -> WorkerIntentBatch {
        let principal = fresh(self.binding.principal_kind, &key);
        let mapping = fresh(self.binding.mapping_kind, &key);
        let binding = self.binding;
        batch
            .push(create(
                &principal,
                [(binding.principal_identity_locator().clone(), identity)],
            ))
            .push(create(
                &mapping,
                [
                    (binding.identity_locator().clone(), external),
                    (binding.status_locator().clone(), AspectValue::Bool(true)),
                ],
            ))
            .push(link(
                binding.relation_kind,
                &key,
                mapping,
                EntityReference::Created(principal.clone()),
            ))
            .push(link(
                self.membership,
                &key,
                principal,
                EntityReference::Existing(directory),
            ))
    }

    pub(super) fn set_status(
        &self,
        batch: WorkerIntentBatch,
        account: EntityId,
        enabled: bool,
    ) -> WorkerIntentBatch {
        let fields = BTreeMap::from([(
            self.binding.status_locator().clone(),
            AspectValue::Bool(enabled),
        )]);
        batch.push(MutationIntent::Entity(EntityMutationIntent::UpdateFields(
            UpdateEntityFieldsIntent::new(account, AspectFieldPatch::from(fields)),
        )))
    }
}

fn fresh(kind_id: KindId, key: &str) -> CreatedEntityRef {
    CreatedEntityRef {
        partition_id: PartitionId::main(),
        kind_id,
        client_key: key.into(),
    }
}

fn create(
    entity: &CreatedEntityRef,
    fields: impl IntoIterator<Item = (AspectFieldLocator, AspectValue)>,
) -> MutationIntent {
    MutationIntent::Create(CreateIntent::Entity(EntitySpec {
        partition_id: entity.partition_id,
        kind_id: entity.kind_id,
        client_key: entity.client_key.clone(),
        fields: AspectFieldPatch::from(fields.into_iter().collect::<BTreeMap<_, _>>()),
    }))
}

fn link(
    kind_id: KindId,
    key: &str,
    source: CreatedEntityRef,
    target: EntityReference,
) -> MutationIntent {
    MutationIntent::Create(CreateIntent::Relation(RelationSpec {
        partition_id: source.partition_id,
        kind_id,
        client_key: key.into(),
        source: EntityReference::Created(source),
        target,
        fields: AspectFieldPatch::default(),
    }))
}
