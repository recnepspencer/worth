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
