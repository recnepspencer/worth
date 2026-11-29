use worth_query_declaration::facade::application_query::ApplicationQueryResultTraversalDirection;
use worth_query_installation::facade::WorthQueryInstalledGraphReadContract;
use worth_relational::facade::runtime::RelationalAdjacencyDirection;

use super::{allocate_result_vector, projection_denial, ResultTreeWork};
use crate::domain_computation::primary_graph::application_query::{
    disclosure::WorthQueryApplicationQueryGovernance,
    observed_source::{
        WorthQueryObservedAdjacencyRevision, WorthQueryObservedFieldRevision,
        WorthQueryObservedSourceFootprint,
    },
    projection::WorthQueryApplicationProjectionNode,
    read_execution::WorthQueryApplicationReadExecutionDenial,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout;

pub mod material_storage;
mod normalization;
pub use normalization::normalize_source_footprint;
mod traversal;
use material_storage::MaterialFootprintStorage;
type Denial = WorthQueryApplicationReadExecutionDenial;

pub fn collect_source_footprints(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    graph: &WorthQueryPrimaryGraphLayout,
    contract: &WorthQueryInstalledGraphReadContract,
    governance: &WorthQueryApplicationQueryGovernance,
    roots: &[WorthQueryApplicationProjectionNode],
    selected_predicate_sources: &[WorthQueryObservedFieldRevision],
    root_path_source: Option<&std::collections::BTreeMap<worth_relational::facade::identity::EntityId, std::sync::Arc<crate::domain_computation::primary_graph::application_query::observed_source::WorthQueryObservedRootSelection>>>,
    work: &mut ResultTreeWork,
    material_source: Option<
        &std::sync::Arc<
            crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation,
        >,
    >,
) -> Result<Vec<WorthQueryObservedSourceFootprint>, WorthQueryApplicationReadExecutionDenial> {
    let storage = MaterialFootprintStorage::new(execution, material_source);
    let mut traversal = traversal::FootprintTraversal::admitted(execution, contract)?;
    storage.slots::<WorthQueryObservedSourceFootprint>(roots.len())?;
    let mut footprints = allocate_result_vector(roots.len(), "source")?;
    for root in roots {
        let mut footprint = WorthQueryObservedSourceFootprint {
            root: root.entity_id(),
            complete: true,
            entities: Vec::new(),
            aspects: Vec::new(),
            adjacencies: Vec::new(),
            relation_fields: Vec::new(),
            member_groups: Vec::new(),
            root_selection: root_path_source
                .map(|sources| {
                    sources
                        .get(&root.entity_id())
                        .cloned()
                        .ok_or_else(|| projection_denial(root.result_path()))
                })
                .transpose()?,
        };
        traversal.collect(
            graph,
            contract,
            governance,
            root,
            work,
            &mut footprint,
            &storage,
        )?;
        for source in selected_predicate_sources {
            if source.entity != root.entity_id() {
                return Err(projection_denial(root.result_path()));
            }
            match footprint.aspects.iter().find(|observed| {
                observed.entity == source.entity
                    && observed.aspect == source.aspect
                    && observed.field == source.field
            }) {
                Some(observed) if observed != source => {
                    return Err(projection_denial(root.result_path()));
                }
                Some(_) => {}
                None => {
                    storage.field_copy(&mut footprint.aspects, source)?;
                    footprint.aspects.push(source.clone());
                    work.charge_source_observation(1, root.result_path())?;
                }
            }
        }
        work.checkpoint(root.result_path())?;
        storage.normalize(&mut footprint)?;
        work.checkpoint(root.result_path())?;

        footprints.push(footprint);
    }
    Ok(footprints)
}

#[allow(clippy::too_many_arguments)]
fn collect_node_content(
    graph: &WorthQueryPrimaryGraphLayout,
    contract: &WorthQueryInstalledGraphReadContract,
    governance: &WorthQueryApplicationQueryGovernance,
    node: &WorthQueryApplicationProjectionNode,
    work: &mut ResultTreeWork,

    footprint: &mut WorthQueryObservedSourceFootprint,
    storage: &MaterialFootprintStorage<'_, '_, '_>,
) -> Result<(), WorthQueryApplicationReadExecutionDenial> {
    footprint.complete &= node.source_dependencies_complete();
    work.checkpoint(node.result_path())?;
    storage.next(&mut footprint.entities)?;
    footprint.entities.push(node.entity_id());
    work.charge_source_observation(1, node.result_path())?;
    let node_aspect_start = footprint.aspects.len();
    for field in contract.projections().iter().filter(|field| {
        field.parent_path() == node.result_path()
            && governance.is_disclosed(field.slot_key_identity().as_ref())
    }) {
        if field.is_relation_field() {
            let observed = node
                .incoming_relation()
                .and_then(|edge| {
                    work.witnesses
                        .relation_field(edge, field.aspect_key(), field.field_key())
                })
                .ok_or_else(|| projection_denial(field.result_path()))?;
            storage.next(&mut footprint.relation_fields)?;
            storage.relation_field(observed)?;
            footprint.relation_fields.push(observed.clone());
            work.charge_source_observation(1, field.result_path())?;
            continue;
        }
        if footprint.aspects[node_aspect_start..]
            .iter()
            .any(|stamped| {
                stamped.aspect == *field.aspect_key() && stamped.field == *field.field_key()
            })
        {
            continue;
        }
        let contract_revision = graph
            .aspect_contract(field.entity(), field.aspect_key())
            .ok_or_else(|| projection_denial(field.result_path()))?
            .revision();
        storage.field(
            &mut footprint.aspects,
            field.entity(),
            field.aspect_key(),
            field.field_key(),
        )?;
        let entity_name = field.entity().to_owned();
        let aspect = field.aspect_key().clone();
        let field_key = field.field_key().clone();

        footprint.aspects.push(WorthQueryObservedFieldRevision {
            entity: node.entity_id(),
            entity_name,
            aspect,
            field: field_key,
            contract_revision,
            native_revision: work
                .witnesses
                .field(node.entity_id(), field.aspect_key(), field.field_key())
                .ok_or_else(|| projection_denial(field.result_path()))?,
        });
        work.charge_source_observation(1, field.result_path())?;
    }
    for projected in node.relations() {
        let relation = contract
            .relations()
            .iter()
            .find(|relation| relation.slot_type() == projected.slot_type())
            .ok_or_else(|| projection_denial(projected.result_path()))?;
        let layout = graph
            .relation(relation.relation())
            .ok_or_else(|| projection_denial(relation.result_path()))?;
        let direction = match relation.direction() {
            ApplicationQueryResultTraversalDirection::Forward => {
                RelationalAdjacencyDirection::Outgoing
            }
            ApplicationQueryResultTraversalDirection::Reverse => {
                RelationalAdjacencyDirection::Incoming
            }
        };
        work.checkpoint(relation.result_path())?;
        let revision = work
            .witnesses
            .adjacency(node.entity_id(), layout.kind, direction)
            .ok_or_else(|| projection_denial(relation.result_path()))?;
        if let Some(predicate) = relation.predicate() {
            for entity_id in projected.predicate_sources() {
                storage.next(&mut footprint.entities)?;
                footprint.entities.push(*entity_id);
                work.charge_source_observation(1, relation.result_path())?;
                let Some((aspect_key, field_key)) = predicate.field_keys() else {
                    continue;
                };
                let contract_revision = graph
                    .aspect_contract(relation.child_entity(), aspect_key)
                    .ok_or_else(|| projection_denial(relation.result_path()))?
                    .revision();
                storage.field(
                    &mut footprint.aspects,
                    relation.child_entity(),
                    aspect_key,
                    field_key,
                )?;
                footprint.aspects.push(WorthQueryObservedFieldRevision {
                    entity: *entity_id,
                    entity_name: relation.child_entity().to_owned(),
                    aspect: aspect_key.clone(),
                    field: field_key.clone(),
                    contract_revision,
                    native_revision: work
                        .witnesses
                        .field(*entity_id, aspect_key, field_key)
                        .ok_or_else(|| projection_denial(relation.result_path()))?,
                });
            }
        }
        let filtered_relation = relation.predicate().is_some();
        storage.slots::<worth_relational::facade::identity::EntityId>(if filtered_relation {
            projected.predicate_sources().len()
        } else {
            projected.rows().len()
        })?;
        let mut endpoints = allocate_result_vector(
            if filtered_relation {
                projected.predicate_sources().len()
            } else {
                projected.rows().len()
            },
            relation.result_path(),
        )?;
        if filtered_relation {
            endpoints.extend_from_slice(projected.predicate_sources());
        } else {
            endpoints.extend(
                projected
                    .rows()
                    .iter()
                    .map(WorthQueryApplicationProjectionNode::entity_id),
            );
        }
        storage.next(&mut footprint.adjacencies)?;
        footprint
            .adjacencies
            .push(WorthQueryObservedAdjacencyRevision {
                anchor: node.entity_id(),
                relation_kind: layout.kind,
                direction,
                native_revision: revision,
                comparison_work_limit: 1,
                endpoints,
            });
    }
    Ok(())
}
