use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_relational::facade::indexes::{
    DerivedIndexDefinition, DerivedIndexDefinitionLookup, DerivedIndexKind,
};
use worth_relational::facade::runtime::RelationalRuntime;

use super::super::schema_layout::WorthQueryPrimaryGraphLayout;

#[derive(Clone, Copy)]
pub enum IndexInstallationPosture {
    Register,
    RequireRecovered,
}

enum IndexInstallation<'runtime> {
    Register(&'runtime RelationalRuntime),
    RequireRecovered(DerivedIndexDefinitionLookup),
}

impl<'runtime> IndexInstallation<'runtime> {
    fn new(runtime: &'runtime RelationalRuntime, posture: IndexInstallationPosture) -> Self {
        match posture {
            IndexInstallationPosture::Register => Self::Register(runtime),
            IndexInstallationPosture::RequireRecovered => {
                Self::RequireRecovered(runtime.index_access().definition_lookup_snapshot())
            }
        }
    }

    fn install(
        &self,
        definition: DerivedIndexDefinition,
    ) -> Result<DerivedIndexDefinition, String> {
        match self {
            Self::Register(runtime) => runtime
                .index_authority()
                .register(definition)
                .map_err(|denial| format!("index registration refused: {denial:?}")),
            Self::RequireRecovered(lookup) => {
                lookup.matching_definition(&definition).ok_or_else(|| {
                    format!(
                        "recovered runtime omitted Query index definition '{}'",
                        definition.name
                    )
                })
            }
        }
    }
}

pub fn register_primary_graph_indexes(
    layout: &mut WorthQueryPrimaryGraphLayout,
    runtime: &RelationalRuntime,
    posture: IndexInstallationPosture,
) -> Result<(), String> {
    let installation = IndexInstallation::new(runtime, posture);
    install_primary_graph_base_indexes(layout, &mut |definition| installation.install(definition))?;
    let mut missing = None;
    layout.register_incoming_sum_indexes(|definition| {
        if let IndexInstallation::RequireRecovered(lookup) = &installation
            && lookup.candidate_count_for_name(&definition.name) == 0
        {
            missing.get_or_insert(definition.name);
            return Ok(None);
        }
        installation
            .install(definition)
            .map(|installed| Some(installed.index_id))
    })?;
    // A pre-R4-B Home has no aggregate definitions and reads through the
    // native snapshot projection until its next program transition.
    if let Some(name) = missing
        && layout.incoming_sum_index_ids().next().is_some()
    {
        return Err(format!(
            "recovered runtime omitted Query index definition '{name}'"
        ));
    }
    // A declared closure or materialized ability is part of the schema
    // identity: a Home installed with it holds its definition.
    layout.register_reachability_indexes(|definition| {
        installation
            .install(definition)
            .map(|installed| Some(installed.index_id))
    })?;
    layout.register_path_materializations(|definition| {
        installation
            .install(definition)
            .map(|installed| Some(installed.index_id))
    })
}

/// One Query definition compiler, with identity issuance supplied by its owner.
pub fn install_primary_graph_indexes(
    layout: &mut WorthQueryPrimaryGraphLayout,
    mut install: impl FnMut(DerivedIndexDefinition) -> Result<DerivedIndexDefinition, String>,
) -> Result<(), String> {
    install_primary_graph_base_indexes(layout, &mut install)?;
    layout.register_incoming_sum_indexes(|definition| {
        install(definition).map(|installed| Some(installed.index_id))
    })?;
    layout.register_reachability_indexes(|definition| {
        install(definition).map(|installed| Some(installed.index_id))
    })?;
    layout.register_path_materializations(|definition| {
        install(definition).map(|installed| Some(installed.index_id))
    })
}

fn install_primary_graph_base_indexes(
    layout: &mut WorthQueryPrimaryGraphLayout,
    install: &mut impl FnMut(DerivedIndexDefinition) -> Result<DerivedIndexDefinition, String>,
) -> Result<(), String> {
    let mut indexes_by_locator = BTreeMap::new();
    for (binding, binding_layout) in layout.principal_bindings_mut() {
        let installed = install(DerivedIndexDefinition {
            index_id: worth_relational::facade::indexes::DerivedIndexId(0),
            name: format!("application-principal.{binding}"),
            kind: DerivedIndexKind::EntityField {
                field_locator: binding_layout.identity_locator().clone(),
            },
            branch_scoped: false,
            unique_entity_kind: None,
        })?;
        binding_layout.index_id = installed.index_id;
        indexes_by_locator.insert(
            (None, binding_layout.identity_locator().clone()),
            installed.index_id,
        );
    }
    for ((entity, aspect, field), field_layout) in layout.equality_fields_mut() {
        let unique_entity_kind = field_layout.unique.then_some(field_layout.entity_kind);
        let scope = (unique_entity_kind, field_layout.locator.clone());
        let index_id = if let Some(index_id) = indexes_by_locator.get(&scope) {
            *index_id
        } else {
            let installed = install(DerivedIndexDefinition {
                index_id: worth_relational::facade::indexes::DerivedIndexId(0),
                name: format!("application-entity.{entity}.{aspect}.{field}"),
                kind: DerivedIndexKind::EntityField {
                    field_locator: field_layout.locator.clone(),
                },
                branch_scoped: false,
                unique_entity_kind,
            })?;
            indexes_by_locator.insert(scope, installed.index_id);
            installed.index_id
        };
        field_layout.equality_index_id = Some(index_id);
    }
    layout.register_relation_equality_indexes(|definition| {
        install(definition).map(|installed| installed.index_id)
    })?;
    layout.register_continuation_orderings(|definition| {
        install(definition).map(|installed| installed.index_id)
    })?;
    layout.register_owned_children(|definition| {
        install(definition).map(|installed| installed.index_id)
    })?;
    layout.register_capability_grant_joins(|definition| {
        install(definition).map(|installed| installed.index_id)
    })?;
    let provider_idempotency = layout.provider_idempotency_mut();
    let installed = install(DerivedIndexDefinition {
        index_id: worth_relational::facade::indexes::DerivedIndexId(0),
        name: "worth-query-provider.idempotency-key".to_owned(),
        kind: DerivedIndexKind::EntityField {
            field_locator: provider_idempotency.key_locator.clone(),
        },
        branch_scoped: false,
        unique_entity_kind: None,
    })?;
    provider_idempotency.key_index_id = installed.index_id;
    let aftermath_causality = layout.provider_aftermath_causality_mut();
    let installed = install(DerivedIndexDefinition {
        index_id: worth_relational::facade::indexes::DerivedIndexId(0),
        name: "worth-query-provider.aftermath-causality-key".to_owned(),
        kind: DerivedIndexKind::EntityField {
            field_locator: aftermath_causality.key_locator.clone(),
        },
        branch_scoped: false,
        unique_entity_kind: None,
    })?;
    aftermath_causality.key_index_id = installed.index_id;
    let lineage = &mut aftermath_causality.lineage;
    for (name, locator, index_id) in [
        (
            "correction-reversal-root",
            &lineage.reversed_root,
            &mut lineage.reversal_root_index,
        ),
        (
            "correction-reversed-source",
            &lineage.reversed_source,
            &mut lineage.reversed_source_index,
        ),
        (
            "correction-consumed-reversal",
            &lineage.consumed_reversal,
            &mut lineage.consumed_reversal_index,
        ),
    ] {
        *index_id = install(DerivedIndexDefinition {
            index_id: worth_relational::facade::indexes::DerivedIndexId(0),
            name: format!("worth-query-provider.{name}"),
            kind: DerivedIndexKind::EntityField {
                field_locator: locator.clone(),
            },
            branch_scoped: false,
            unique_entity_kind: None,
        })?
        .index_id;
    }
    worth_query_execution_layout::facade::workflow_schema::register_indexes(
        layout.workflow_mut(),
        |definition| install(definition),
    )?;
    let read_indexes = worth_query_execution_layout::facade::WorkflowReadIndexes::install(
        layout.workflow(),
        install,
    )?;
    layout.set_workflow_reads(read_indexes);
    Ok(())
}

/// The complete installed inventory, in the native identity order used by maintenance.
pub fn primary_index_inventory(
    layout: &WorthQueryPrimaryGraphLayout,
) -> Arc<[worth_relational::facade::indexes::DerivedIndexId]> {
    let principal_identity_index_ids = layout
        .principal_bindings()
        .map(|(_, binding)| binding.index_id)
        .collect::<BTreeSet<_>>();
    principal_identity_index_ids
        .iter()
        .copied()
        .chain(layout.equality_index_ids())
        .chain(layout.relation_equality_index_ids())
        .chain(layout.incoming_sum_index_ids())
        .chain(layout.reachability_index_ids())
        .chain(layout.path_materializations().map(|(_, _, index)| index))
        .chain(layout.continuation_ordering_index_ids())
        .chain(layout.owned_children_index_ids())
        .chain(layout.capability_grant_join_index_ids())
        .chain(
            layout
                .workflow_reads()
                .into_iter()
                .flat_map(|indexes| [indexes.instances, indexes.transitions]),
        )
        .chain(std::iter::once(layout.provider_idempotency().key_index_id))
        .chain(std::iter::once(
            layout.provider_aftermath_causality().key_index_id,
        ))
        .chain([
            layout
                .provider_aftermath_causality()
                .lineage
                .reversal_root_index,
            layout
                .provider_aftermath_causality()
                .lineage
                .reversed_source_index,
            layout
                .provider_aftermath_causality()
                .lineage
                .consumed_reversal_index,
        ])
        .chain(std::iter::once(
            layout.workflow().instance.identity_index_id,
        ))
        .chain(std::iter::once(layout.workflow().lineage.identity_index_id))
        .chain(std::iter::once(
            layout.workflow().definition.content_identity_index_id,
        ))
        .chain(std::iter::once(
            layout.workflow().captured_input.identity_index_id,
        ))
        .chain(std::iter::once(
            layout.workflow().transition.identity_index_id,
        ))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
        .into()
}
