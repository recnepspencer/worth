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
mod traversal;
use material_storage::MaterialFootprintStorage;
use worth_relational::facade::{
    query::stable_read_order::stable, transactions::RelationalExecutionDenialCause as Cause,
};
type Denial = WorthQueryApplicationReadExecutionDenial;
type Storage<'a, 'request, 'authority> = MaterialFootprintStorage<'a, 'request, 'authority>;

fn ordering_denial(cause: Cause) -> Denial {
    super::super::denial::relational_read_denial(cause, "managed footprint order")
}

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

pub fn normalize_source_footprint(footprint: &mut WorthQueryObservedSourceFootprint) {
    footprint.aspects.sort_by(|left, right| {
        (left.entity, &left.aspect, &left.field).cmp(&(right.entity, &right.aspect, &right.field))
    });
    footprint.aspects.dedup();
    footprint.entities.sort();
    footprint.entities.dedup();
    footprint.adjacencies.sort_by(|left, right| {
        (left.anchor, left.relation_kind, left.direction as u8).cmp(&(
            right.anchor,
            right.relation_kind,
            right.direction as u8,
        ))
    });
    footprint.adjacencies.dedup();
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

fn dedup<T>(
    storage: &Storage<'_, '_, '_>,
    values: &mut Vec<T>,
    mut equal: impl FnMut(&T, &T) -> Result<bool, Denial>,
) -> Result<(), Denial> {
    let mut kept = 0;
    for index in 0..values.len() {
        storage.work(1)?;
        if kept > 0 && equal(&values[kept - 1], &values[index])? {
            continue;
        }
        if kept != index {
            storage.work(1)?;
            values.swap(kept, index);
        }
        kept += 1;
    }
    values.truncate(kept);
    Ok(())
}
fn field_work(
    storage: &Storage<'_, '_, '_>,
    left: &WorthQueryObservedFieldRevision,
    right: &WorthQueryObservedFieldRevision,
) -> Result<(), Denial> {
    let bytes = [left, right]
        .iter()
        .try_fold(
            2 * size_of::<WorthQueryObservedFieldRevision>(),
            |n, field| {
                n.checked_add(field.entity_name.len())?
                    .checked_add(field.aspect.as_str().len())?
                    .checked_add(field.field.as_str().len())
            },
        )
        .ok_or_else(|| ordering_denial(Cause::WorkCounterOverflow))?;
    storage.work(bytes)
}
fn normalize_metered(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    storage: &Storage<'_, '_, '_>,
    footprint: &mut WorthQueryObservedSourceFootprint,
) -> Result<(), Denial> {
    // Lengths are O(1); admission precedes every variable traversal below.
    let visits = footprint
        .entities
        .len()
        .checked_add(footprint.aspects.len())
        .and_then(|n| n.checked_add(footprint.adjacencies.len()))
        .ok_or_else(|| ordering_denial(Cause::WorkCounterOverflow))?;
    storage.work(visits)?;
    stable(
        execution,
        &mut footprint.aspects,
        |units| storage.work(units),
        ordering_denial,
        |l, r| {
            field_work(storage, l, r)?;
            Ok((l.entity, &l.aspect, &l.field).cmp(&(r.entity, &r.aspect, &r.field)))
        },
    )?;
    dedup(storage, &mut footprint.aspects, |l, r| {
        field_work(storage, l, r)?;
        Ok(l == r)
    })?;
    stable(
        execution,
        &mut footprint.entities,
        |units| storage.work(units),
        ordering_denial,
        |l, r| {
            storage.work(2 * size_of_val(l))?;
            Ok(l.cmp(r))
        },
    )?;
    dedup(storage, &mut footprint.entities, |l, r| {
        storage.work(2 * size_of_val(l))?;
        Ok(l == r)
    })?;
    stable(
        execution,
        &mut footprint.adjacencies,
        |units| storage.work(units),
        ordering_denial,
        |l, r| {
            storage.work(2 * size_of_val(l))?;
            Ok((l.anchor, l.relation_kind, l.direction as u8).cmp(&(
                r.anchor,
                r.relation_kind,
                r.direction as u8,
            )))
        },
    )?;
    dedup(storage, &mut footprint.adjacencies, |l, r| {
        let bytes = l
            .endpoints
            .len()
            .checked_add(r.endpoints.len())
            .and_then(|n| n.checked_mul(size_of::<worth_relational::facade::identity::EntityId>()))
            .and_then(|n| n.checked_add(2 * size_of_val(l)))
            .ok_or_else(|| ordering_denial(Cause::WorkCounterOverflow))?;
        storage.work(bytes)?;
        Ok(l == r)
    })
}
