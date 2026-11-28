//! A surviving link into an unavailable member refuses only its own aggregate.
use super::netting::multi_chain::{round, two_routes};
use super::orbits::seed_orbits;
use super::*;
use crate::relational::coupled_producers::fixture::orbit::{
    AggregateGraph, AGGREGATE, MEMBER, NEXT,
};
use worth_relational::facade::runtime::PinnedAggregateReadOptions;

#[test]
fn stored_components_report_an_unavailable_endpoint_in_the_requested_cohort() {
    assert_retracted_aggregate(AggregateGraph::Components);
}

#[test]
fn stored_orbits_report_an_unavailable_endpoint_in_the_requested_cohort() {
    assert_retracted_aggregate(AggregateGraph::Orbit);
}

#[test]
fn derived_components_report_an_unavailable_endpoint_in_the_requested_cohort() {
    assert_retracted_aggregate(AggregateGraph::DerivedComponents);
}

fn assert_retracted_aggregate(graph: AggregateGraph) {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let world = two_routes(World::with_aggregate_graph(execution, graph));
    let [(a, _), (y, y_next)] = seed_orbits(&world, execution);
    let orbit = matches!(graph, AggregateGraph::Orbit);
    world
        .prepare(
            execution,
            &assemble(|execution, candidate| {
                let b = append_member(&world, execution, candidate, orbit)?;
                append_links(&world, execution, candidate, y, y_next, b, orbit)?;
                let current = candidate.pin_source(execution)?;
                let options = PinnedAggregateReadOptions {
                    include_successor_walk_edges: orbit,
                    include_touched_revision_witness: true,
                };
                let scope = |member| {
                    PinnedAggregateReadScope::for_definition(AGGREGATE, member)
                        .with_options(options)
                };
                let projected = |member: EntityId| {
                    PinnedAggregateReadScope::for_member_definition(AGGREGATE, member.into())
                        .with_options(options)
                };
                let reached = current
                    .read_aggregate(
                        execution,
                        PinnedAggregateReadScope::for_definition(AGGREGATE, y),
                    )
                    .unwrap();
                assert_eq!(reached.len(), 2);
                assert!(reached.contains(y) && reached.contains(b));
                let independent = current.read_aggregate(execution, scope(a)).unwrap();

                // Use a fresh pin for each surface so its evidence cannot come
                // from a previous read's unavailable endpoint.
                let pin = candidate.pin_chain(execution, 0)?;
                let unaffected = pin.read_aggregate(execution, scope(a)).unwrap();
                assert_eq!(unaffected.identity(), independent.identity());
                assert_eq!(unaffected.len(), 1);
                assert!(unaffected.contains(a));
                let overlay = pin.coupled_chain_overlay().unwrap();
                assert_eq!(overlay.unavailable_entity(), None);
                assert_eq!(
                    pin.read_aggregate(execution, scope(y)).unwrap_err().kind,
                    PinnedAggregateReadDenialKind::MemberUnavailable,
                );
                assert_eq!(overlay.unavailable_entity(), Some(b));

                let pin = candidate.pin_chain(execution, 0)?;
                let unaffected = pin
                    .read_projected_aggregate(execution, projected(a))
                    .unwrap();
                assert_eq!(unaffected.identity(), independent.identity());
                assert_eq!(unaffected.len(), 1);
                assert!(unaffected.contains(&a.into()));
                let witness = unaffected.touched_witness().unwrap();
                assert_eq!(witness.touched_entities.len(), 1);
                let overlay = pin.coupled_chain_overlay().unwrap();
                assert_eq!(overlay.unavailable_entity(), None);
                assert_eq!(
                    pin.read_projected_aggregate(execution, projected(y))
                        .unwrap_err()
                        .kind,
                    PinnedAggregateReadDenialKind::MemberUnavailable,
                );
                assert_eq!(overlay.unavailable_entity(), Some(b));
                if orbit {
                    // Retract y's retargeting before the commit-boundary check
                    // for the two incoming links at b.
                    round(&world, execution, candidate, 1, &["link-witness"], vec![])?;
                }
                Ok(())
            }),
        )
        .unwrap();
}

fn append_member(
    world: &World,
    execution: &ExecutionRequest<'_, '_>,
    candidate: &mut Candidate<'_>,
    orbit: bool,
) -> Result<EntityId, Failure> {
    let reference = CreatedEntityRef {
        kind_id: MEMBER,
        ..target("chain-b")
    };
    let batch = WorkerIntentBatch::new("birth-b").push(MutationIntent::Create(
        CreateIntent::Entity(EntitySpec {
            partition_id: reference.partition_id,
            kind_id: MEMBER,
            client_key: reference.client_key.clone(),
            fields: AspectFieldPatch::default(),
        }),
    ));
    let batch = if orbit {
        let b = EntityReference::Created(reference.clone());
        batch.push(link("b-to-b", b.clone(), b))
    } else {
        batch
    };
    let family = "owned";
    let meaning = world.meaning(family);
    candidate.append_publication(
        execution,
        RelationalCoupledProducerPosture::Publication(RequiredOutputPublication::Birth {
            admission: world.owner.admit_required_output(family, [3; 32]),
            absence: Some(world.absence(execution, family)),
            meaning: meaning.clone(),
            roles: vec![RequiredOutputRoleTarget {
                role: "chain-b".into(),
                entity_name: "orbit-member".into(),
                kind: MEMBER,
                posture: RequiredOutputRolePosture::Create,
                target: EntityReference::Created(reference),
            }],
        }),
        &none(),
        vec![batch],
    )?;
    Ok(candidate
        .appended_output_entities(execution, family, &meaning)?
        .unwrap()[0])
}

fn append_links(
    world: &World,
    execution: &ExecutionRequest<'_, '_>,
    candidate: &mut Candidate<'_>,
    y: EntityId,
    y_next: RelationId,
    b: EntityId,
    orbit: bool,
) -> Result<(), Failure> {
    let batch = create("link-witness").push(MutationIntent::Relation(
        RelationMutationIntent::UpdateEndpoints(UpdateRelationEndpointsIntent {
            relation_id: y_next,
            kind_id: NEXT,
            source: EntityReference::Existing(y),
            target: EntityReference::Existing(b),
        }),
    ));
    let batch = if orbit {
        batch
    } else {
        batch.push(link(
            "b-to-y",
            EntityReference::Existing(b),
            EntityReference::Existing(y),
        ))
    };
    let family = "second";
    candidate.append_publication(
        execution,
        RelationalCoupledProducerPosture::Publication(RequiredOutputPublication::Birth {
            admission: world.owner.admit_required_output(family, [3; 32]),
            absence: Some(world.absence(execution, family)),
            meaning: world.meaning(family),
            roles: vec![created("link-witness")],
        }),
        &none(),
        vec![batch],
    )
}

fn link(key: &str, source: EntityReference, target: EntityReference) -> MutationIntent {
    MutationIntent::Create(CreateIntent::Relation(RelationSpec {
        partition_id: source.partition_id(),
        kind_id: NEXT,
        client_key: ClientKey::raw(key),
        source,
        target,
        fields: AspectFieldPatch::default(),
    }))
}

#[test]
fn candidate_derived_aggregates_filter_a_deferred_edge_to_a_retired_member() {
    use worth_relational::facade::runtime::RelationEdgeStep;
    use worth_relational::facade::storage::RecordLifecycleState;

    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    for graph in [
        AggregateGraph::DerivedComponents,
        AggregateGraph::DerivedOrbit,
    ] {
        let orbit = matches!(graph, AggregateGraph::DerivedOrbit);
        let world = World::with_aggregate_graph(execution, graph);
        let [(b, b_loop), (independent, _)] = seed_orbits(&world, execution);
        let (a, deferred) = publish_owned_cycle(&world, execution, b, b_loop);

        let prefix = WorkerIntentBatch::new("retire-b")
            .push(MutationIntent::Entity(EntityMutationIntent::Delete(
                DeleteEntityIntent { entity_id: b },
            )))
            .push(link(
                "surviving-loop",
                EntityReference::Existing(a),
                EntityReference::Existing(a),
            ));
        let inspected = std::cell::Cell::new(false);
        // The authored prefix can be temporarily open. Inspect that genuine
        // applied pin and discard the proposal without publishing it.
        let result = world.prepare_with_prefix(
            execution,
            prefix,
            &assemble(|execution, candidate| {
                let pin = candidate.pin_source(execution)?;
                let edge = pin
                    .project_read()
                    .read_exact_relation_metadata(execution, deferred)
                    .unwrap()
                    .expect("the foreign publication's edge is still present");
                assert_eq!(
                    (edge.source, edge.target, edge.lifecycle),
                    (a, b, RecordLifecycleState::Live)
                );
                let scope = PinnedAggregateReadScope::for_member_definition(AGGREGATE, a.into())
                    .with_options(PinnedAggregateReadOptions {
                        include_successor_walk_edges: orbit,
                        include_touched_revision_witness: true,
                    });
                let read = pin.read_projected_aggregate(execution, scope).unwrap();
                assert_eq!(read.members().cloned().collect::<Vec<_>>(), vec![a.into()]);
                let witness = read.touched_witness().unwrap();
                assert_eq!(
                    witness
                        .touched_entities
                        .iter()
                        .map(|(entity, _)| *entity)
                        .collect::<Vec<_>>(),
                    vec![a]
                );
                assert!(!witness.touched_adjacencies.is_empty());
                if orbit {
                    assert!(matches!(&witness.ordered_walk_edges[..],
                        [RelationEdgeStep::Derived { source, target }]
                            if source.entity() == Some(a) && target.entity() == Some(a)));
                }
                let unaffected = pin
                    .read_aggregate(
                        execution,
                        PinnedAggregateReadScope::for_definition(AGGREGATE, independent)
                            .with_options(PinnedAggregateReadOptions {
                                include_successor_walk_edges: orbit,
                                include_touched_revision_witness: true,
                            }),
                    )
                    .unwrap();
                assert_eq!(unaffected.members().collect::<Vec<_>>(), [independent]);
                inspected.set(true);
                Ok(())
            }),
        );
        assert!(
            inspected.get(),
            "the applied pin was never inspected: {result:?}"
        );
    }
}

fn publish_owned_cycle(
    world: &World,
    execution: &ExecutionRequest<'_, '_>,
    b: EntityId,
    b_loop: RelationId,
) -> (EntityId, RelationId) {
    let mut tx = begin_main_transaction(&world.runtime);
    let a = CreatedEntityRef {
        kind_id: MEMBER,
        ..target("owns-deferred-edge")
    };
    let owned = EntityReference::Created(a.clone());
    let batch = WorkerIntentBatch::new("owned-cycle")
        .push(MutationIntent::Create(CreateIntent::Entity(EntitySpec {
            partition_id: a.partition_id,
            kind_id: a.kind_id,
            client_key: a.client_key.clone(),
            fields: AspectFieldPatch::default(),
        })))
        .push(MutationIntent::Relation(
            RelationMutationIntent::UpdateEndpoints(UpdateRelationEndpointsIntent {
                relation_id: b_loop,
                kind_id: NEXT,
                source: EntityReference::Existing(b),
                target: owned.clone(),
            }),
        ))
        .push(link(
            "deferred-edge",
            owned.clone(),
            EntityReference::Existing(b),
        ));
    tx.push_batch(batch, execution.allocation_policy()).unwrap();
    let proposal = tx
        .validate(execution, &world.runtime)
        .unwrap()
        .bind_required_output_publication(
            &world.installed,
            RequiredOutputPublication::Birth {
                admission: world.owner.admit_required_output("owned", [1; 32]),
                absence: Some(world.absence(execution, "owned")),
                meaning: world.meaning("owned"),
                roles: vec![RequiredOutputRoleTarget {
                    role: "owned-member".into(),
                    entity_name: "orbit-member".into(),
                    kind: MEMBER,
                    posture: RequiredOutputRolePosture::Create,
                    target: owned,
                }],
            },
        )
        .unwrap();
    let committed = world.publish(execution, proposal);
    let a = committed.created_entity(&a).unwrap();
    let projection = world
        .runtime
        .read_truth()
        .project_snapshot(&committed.snapshot)
        .unwrap();
    let edges = projection
        .outgoing_relations_of_kind(execution, a, NEXT)
        .unwrap();
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].target, b);
    release_test_commit_snapshot(&world.runtime, &committed);
    (a, edges[0].relation_id)
}
