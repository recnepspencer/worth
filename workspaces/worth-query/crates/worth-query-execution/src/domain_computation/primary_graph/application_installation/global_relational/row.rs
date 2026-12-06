//! Resolve typed selectors and lower authoritative changes into Native intents.
use super::{authorization::AuthorizedScope, GlobalQueryApplication, GlobalQueryDenial};
use std::collections::BTreeMap;
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::{
    fragment::RecordSelection, ApplicationScalarValueBinding, ApplicationSchema,
    TypedMutationIntent,
};
use worth_relational::facade::{
    identity::PartitionId,
    indexes::{BoundedEntityFieldSelectedLookup, BoundedIndexParityMode},
    transactions::{
        AspectFieldPatch, CreateIntent, EntityMutationIntent, EntitySpec, MutationIntent,
        UpdateEntityFieldsIntent, WorkerIntentBatch,
    },
};
use worth_runtime_world::facade::GlobalRelationalRead;

impl<S: ApplicationSchema> GlobalQueryApplication<S> {
    pub(super) fn lookup_scope<F: RecordSelection>(
        &self,
        request: &ExecutionRequest<'_, '_>,
        source: &GlobalRelationalRead<'_>,
        field: F,
        value: &F::Value,
    ) -> Result<AuthorizedScope, GlobalQueryDenial> {
        use GlobalQueryDenial as Denial;
        let layout = &self.installation.layout;
        let column = layout
            .equality_field(field.entity(), field.aspect(), field.field())
            .ok_or(Denial::InvalidScope)?;
        let index = layout
            .equality_selector_index(field.entity(), field.aspect(), field.field())
            .ok_or(Denial::InvalidScope)?;
        let kind = layout
            .entity_kind(field.entity())
            .ok_or(Denial::InvalidScope)?;
        let value = F::Binding::encode(value).map_err(|_| Denial::InvalidScope)?;
        source.ensure_field_index(
            index,
            crate::domain_computation::primary_graph::index_maintenance_budget::ordinary_index_maintenance_budget(),
            request,
        ).map_err(Denial::Index)?;
        let found = source
            .lookup_field(
                BoundedEntityFieldSelectedLookup::new(
                    source.visibility(),
                    index,
                    kind,
                    &column.locator,
                    &value,
                    2,
                ),
                BoundedIndexParityMode::Production,
                request,
            )
            .map_err(|cause| Denial::Lookup(cause.kind()))?;
        let [entity] = found.candidate_entity_ids() else {
            return Err(Denial::InvalidScope);
        };
        if found.overflowed() {
            return Err(Denial::InvalidScope);
        }
        Ok(AuthorizedScope {
            entity: *entity,
            kind,
        })
    }

    pub(super) fn stage<O, I>(
        &self,
        edits: TypedMutationIntent<S, O, I>,
        entity: &str,
        creation_key: Option<String>,
        scope: AuthorizedScope,
    ) -> Result<WorkerIntentBatch, GlobalQueryDenial> {
        use GlobalQueryDenial as Denial;
        let layout = &self.installation.layout;
        let kind = layout.entity_kind(entity).ok_or(Denial::InvalidRecord)?;
        if layout.is_signed_entity_kind(kind) || layout.signing_lifecycle.is_record(kind) {
            return Err(Denial::UnsupportedOperation);
        }
        let mut writes = BTreeMap::new();
        for write in edits.writes() {
            let field = layout
                .field(entity, write.aspect(), write.field())
                .filter(|field| !field.requires_record_write)
                .ok_or(Denial::InvalidRecord)?;
            writes.insert(field.locator.clone(), write.value().clone());
        }
        let fields = AspectFieldPatch::new(writes);
        let native = match creation_key {
            Some(key) => MutationIntent::Create(CreateIntent::Entity(EntitySpec {
                partition_id: PartitionId::main(),
                kind_id: kind,
                client_key: key.into(),
                fields,
            })),
            None if kind == scope.kind => {
                MutationIntent::Entity(EntityMutationIntent::UpdateFields(
                    UpdateEntityFieldsIntent::new(scope.entity, fields),
                ))
            }
            None => return Err(Denial::InvalidScope),
        };
        Ok(WorkerIntentBatch::new(edits.operation()).push(native))
    }
}
