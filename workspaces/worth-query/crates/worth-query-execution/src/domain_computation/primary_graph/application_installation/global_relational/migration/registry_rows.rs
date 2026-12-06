//! Compare legacy registry images, then lower the main image to global records.
use super::{
    GlobalQueryInstallation, PrincipalRegistryKindTransfer, PrincipalRegistryMigration,
    PrincipalRegistryMigrationDenial as Denial,
};
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;
use std::collections::{BTreeMap, BTreeSet};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{AspectValue, ContractValidatedAspectValueView, InternedString};
use worth_query_declaration::facade::application_schema::{
    ApplicationSchema, ApplicationSchemaMember,
};
use worth_relational::facade::{
    identity::{EntityId, KindId, PartitionId},
    runtime::{BoundedEntityKindTruthRead, BoundedRelationKindTruthRead, VisibilityProjectionView},
    transactions::{
        AspectFieldPatch, CreateIntent, CreatedEntityRef, EntityReference, EntitySpec,
        MutationIntent, RelationSpec, WorkerIntentBatch,
    },
};

pub(super) struct RegistryRows {
    entities: Vec<BoundedEntityKindTruthRead>,
    relations: Vec<BoundedRelationKindTruthRead>,
}

pub(super) struct RegistryKinds {
    entities: Vec<KindId>,
    relations: Vec<KindId>,
    maximum: usize,
}

impl RegistryKinds {
    pub(super) fn bind(
        migration: &PrincipalRegistryMigration,
        layout: &WorthQueryPrimaryGraphLayout,
        name: fn(&PrincipalRegistryKindTransfer) -> &str,
    ) -> Result<Self, Denial> {
        let entities = migration
            .entities
            .iter()
            .map(|transfer| {
                layout
                    .entity_kind(name(transfer))
                    .ok_or(Denial::InvalidRegistry)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let relations = migration
            .relations
            .iter()
            .map(|transfer| {
                layout
                    .relation(name(transfer))
                    .map(|relation| relation.kind)
                    .ok_or(Denial::InvalidRegistry)
            })
            .collect::<Result<Vec<_>, _>>()?;
        if entities.iter().collect::<BTreeSet<_>>().len() != entities.len()
            || relations.iter().collect::<BTreeSet<_>>().len() != relations.len()
        {
            return Err(Denial::InvalidRegistry);
        }
        Ok(Self {
            entities,
            relations,
            maximum: migration.maximum_work_per_kind.get(),
        })
    }
}

impl RegistryKinds {
    pub(super) fn carries_principal_registry(
        &self,
        predecessor: &WorthQueryPrimaryGraphLayout,
        target: &Self,
        global: &WorthQueryPrimaryGraphLayout,
    ) -> bool {
        let entities: BTreeMap<_, _> = self.entities.iter().zip(&target.entities).collect();
        let relations: BTreeMap<_, _> = self.relations.iter().zip(&target.relations).collect();
        let mut bindings = predecessor
            .principal_bindings()
            .filter_map(|(_, binding)| {
                let mapping = *entities.get(&binding.mapping_kind)?;
                let target = entities.get(&binding.principal_kind).copied();
                let relation = relations.get(&binding.relation_kind).copied();
                Some(global.principal_bindings().any(|(_, destination)| {
                    *mapping == destination.mapping_kind
                        && target == Some(&destination.principal_kind)
                        && relation == Some(&destination.relation_kind)
                }))
            })
            .peekable();
        bindings.peek().is_some() && bindings.all(|moves_complete_binding| moves_complete_binding)
    }
}

impl RegistryRows {
    pub(super) fn read(
        kinds: &RegistryKinds,
        view: &VisibilityProjectionView,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, Denial> {
        let entities = kinds
            .entities
            .iter()
            .map(|kind| {
                view.bounded_entities_of_kind(request, *kind, kinds.maximum)
                    .map_err(|_| Denial::ReadRegistry)?
                    .map_err(|_| Denial::ReadRegistry)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let relations = kinds
            .relations
            .iter()
            .map(|kind| {
                view.bounded_relations_of_kind(request, *kind, kinds.maximum)
                    .map_err(|_| Denial::ReadRegistry)?
                    .map_err(|_| Denial::ReadRegistry)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            entities,
            relations,
        })
    }

    pub(super) fn same_registry(&self, other: &Self) -> bool {
        self.entities
            .iter()
            .zip(&other.entities)
            .all(|(left, right)| {
                left.records()
                    .iter()
                    .map(|row| (row.entity_id, &row.authoritative_aspect_state))
                    .eq(right
                        .records()
                        .iter()
                        .map(|row| (row.entity_id, &row.authoritative_aspect_state)))
            })
            && self
                .relations
                .iter()
                .zip(&other.relations)
                .all(|(left, right)| {
                    left.records()
                        .iter()
                        .map(|row| {
                            (
                                row.relation_id,
                                row.source,
                                row.target,
                                &row.authoritative_aspect_state,
                            )
                        })
                        .eq(right.records().iter().map(|row| {
                            (
                                row.relation_id,
                                row.source,
                                row.target,
                                &row.authoritative_aspect_state,
                            )
                        }))
                })
    }

    pub(super) fn lower<S: ApplicationSchema>(
        self,
        migration: &PrincipalRegistryMigration,
        predecessor: &WorthQueryPrimaryGraphLayout,
        global: &GlobalQueryInstallation<S>,
    ) -> Result<WorkerIntentBatch, Denial> {
        let mut keys = BTreeMap::new();
        let mut batch = WorkerIntentBatch::new("principal-registry-import");
        for (rows, kind) in self.entities.into_iter().zip(&migration.entities) {
            let kind_id = global
                .layout
                .entity_kind(&kind.global)
                .ok_or(Denial::InvalidRegistry)?;
            let members = global.schema.installed_declaration().members();
            for row in rows.into_records() {
                let mut fields = BTreeMap::new();
                let state = row.authoritative_aspect_state.ok_or(Denial::ReadRegistry)?;
                for member in members {
                    let ApplicationSchemaMember::Field {
                        entity,
                        aspect,
                        field,
                        ..
                    } = member
                    else {
                        continue;
                    };
                    if entity != &kind.global {
                        continue;
                    }
                    let Some(source) = predecessor.field_locator(&kind.predecessor, aspect, field)
                    else {
                        continue;
                    };
                    let Some(value) = state.get(source.aspect().aspect_key()) else {
                        continue;
                    };
                    let value = match value.view() {
                        ContractValidatedAspectValueView::Scalar(value) => Some(value),
                        ContractValidatedAspectValueView::Struct(fields) => {
                            fields.get(&source.field_path().fields()[0])
                        }
                    };
                    if let Some(value) = value {
                        portable(value)?;
                        let target = global
                            .layout
                            .field_locator(entity, aspect, field)
                            .ok_or(Denial::InvalidRegistry)?;
                        fields.insert(target.clone(), value.clone());
                    }
                }
                let reference = CreatedEntityRef {
                    partition_id: PartitionId::main(),
                    kind_id,
                    client_key: import_key(row.entity_id).into(),
                };
                if keys.insert(row.entity_id, reference.clone()).is_some() {
                    return Err(Denial::InvalidRegistry);
                }
                batch = batch.push(MutationIntent::Create(CreateIntent::Entity(EntitySpec {
                    partition_id: reference.partition_id,
                    kind_id,
                    client_key: reference.client_key,
                    fields: AspectFieldPatch::from(fields),
                })));
            }
        }
        for (rows, kind) in self.relations.into_iter().zip(&migration.relations) {
            let layout = global
                .layout
                .relation(&kind.global)
                .ok_or(Denial::InvalidRegistry)?;
            for (ordinal, row) in rows.into_records().into_iter().enumerate() {
                if row
                    .authoritative_aspect_state
                    .is_some_and(|state| !state.aspects().is_empty())
                {
                    return Err(Denial::InvalidRegistry);
                }
                let source = keys
                    .get(&row.source)
                    .filter(|entity| entity.kind_id == layout.from)
                    .ok_or(Denial::InvalidRegistry)?;
                let target = keys
                    .get(&row.target)
                    .filter(|entity| entity.kind_id == layout.to)
                    .ok_or(Denial::InvalidRegistry)?;
                batch = batch.push(MutationIntent::Create(CreateIntent::Relation(
                    RelationSpec {
                        partition_id: PartitionId::main(),
                        kind_id: layout.kind,
                        client_key: format!("registry-import-{ordinal}").into(),
                        source: EntityReference::Created(source.clone()),
                        target: EntityReference::Created(target.clone()),
                        fields: AspectFieldPatch::default(),
                    },
                )));
            }
        }
        Ok(batch)
    }
}

fn import_key(entity: EntityId) -> String {
    format!(
        "registry-import-{}-{}-{}",
        entity.partition_id.0, entity.local_slot.0, entity.generation.0
    )
}

fn portable(value: &AspectValue) -> Result<(), Denial> {
    if matches!(
        value,
        AspectValue::String(InternedString::Symbol(_))
            | AspectValue::EntityRef(_)
            | AspectValue::ContentRef(_)
    ) {
        return Err(Denial::InvalidRegistry);
    }
    Ok(())
}
