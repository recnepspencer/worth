//! The native walk and aggregate consume one chain-retracted orbit image.
use super::*;
use crate::relational::coupled_producers::fixture::orbit::{MEMBER, NEXT};
use worth_foundational::facade::RelationDirection;

pub(super) fn seed_orbits(
    world: &World,
    execution: &ExecutionRequest<'_, '_>,
) -> [(EntityId, RelationId); 2] {
    let mut tx = begin_main_transaction(&world.runtime);
    let mut batch = WorkerIntentBatch::new("two-orbits");
    let keys = ["a", "b"];
    let member = |key| CreatedEntityRef {
        kind_id: MEMBER,
        ..target(key)
    };
    for key in keys {
        let reference = member(key);
        batch = batch
            .push(MutationIntent::Create(CreateIntent::Entity(EntitySpec {
                partition_id: reference.partition_id,
                kind_id: MEMBER,
                client_key: reference.client_key.clone(),
                fields: AspectFieldPatch::default(),
            })))
            .push(MutationIntent::Create(CreateIntent::Relation(
                RelationSpec {
                    partition_id: reference.partition_id,
                    kind_id: NEXT,
                    client_key: reference.client_key.clone(),
                    source: EntityReference::Created(reference.clone()),
                    target: EntityReference::Created(reference),
                    fields: AspectFieldPatch::default(),
                },
            )));
    }
    tx.push_batch(batch, execution.allocation_policy()).unwrap();
    let committed = tx.commit(execution, &world.runtime).unwrap();
    let pin = world
        .runtime
        .read_truth()
        .project_snapshot(&committed.snapshot)
        .unwrap();
    let seeded = keys.map(|key| {
        let root = committed.created_entity(&member(key)).unwrap();
        let edges = pin
            .outgoing_relations_of_kind(execution, root, NEXT)
            .unwrap();
        (root, edges[0].relation_id)
    });
    release_test_commit_snapshot(&world.runtime, &committed);
    seeded
}

#[test]
fn chain_orbits_restore_relinked_and_deleted_members_for_the_same_walk() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    for delete in [false, true] {
        let world = World::with_orbit(execution);
        let [(a, a_next), (b, b_next)] = seed_orbits(&world, execution);
        world
            .prepare(
                execution,
                &assemble(|execution, candidate| {
                    let change = if delete {
                        create("owned-output")
                            .push(MutationIntent::Relation(RelationMutationIntent::Delete(
                                DeleteRelationIntent {
                                    relation_id: a_next,
                                },
                            )))
                            .push(MutationIntent::Entity(EntityMutationIntent::Delete(
                                DeleteEntityIntent { entity_id: a },
                            )))
                    } else {
                        let relink = |id, from, to| {
                            MutationIntent::Relation(RelationMutationIntent::UpdateEndpoints(
                                UpdateRelationEndpointsIntent {
                                    relation_id: id,
                                    kind_id: NEXT,
                                    source: EntityReference::Existing(from),
                                    target: EntityReference::Existing(to),
                                },
                            ))
                        };
                        create("owned-output")
                            .push(relink(a_next, a, b))
                            .push(relink(b_next, b, a))
                    };
                    candidate.append_publication(
                        execution,
                        birth(&world, execution, &["owned-output"]),
                        &none(),
                        vec![change],
                    )?;
                    let raw = candidate.pin_source(execution)?;
                    let raw_group =
                        raw.read_aggregate(execution, PinnedAggregateReadScope::new(NEXT, a));
                    if delete {
                        assert_eq!(
                            raw_group.unwrap_err().kind,
                            PinnedAggregateReadDenialKind::MemberUnavailable
                        );
                    } else {
                        assert_eq!(raw_group.unwrap().len(), 2);
                    }
                    let chain = candidate.pin_chain(execution, 0)?;
                    let group = chain
                        .read_aggregate(execution, PinnedAggregateReadScope::new(NEXT, a))
                        .unwrap();
                    let walk = chain
                        .complete_relation_walk(
                            execution,
                            PinnedStructuralWalkScope::new(
                                &[a],
                                MEMBER,
                                NEXT,
                                RelationDirection::Forward,
                            ),
                        )
                        .unwrap();
                    assert_eq!(group.len(), 1);
                    assert!(group.contains(a));
                    assert_eq!(walk.visits()[0].entity.entity_id, a);
                    assert_eq!(walk.relations()[0].relation_id, a_next);
                    assert_eq!(walk.relations()[0].target, a);
                    assert_eq!(walk.visits().len(), group.len());
                    let bounds = PinnedAggregateReadScope::new(NEXT, a).with_work_limit(Some(0));
                    assert_eq!(
                        chain.read_aggregate(execution, bounds).unwrap_err().kind,
                        PinnedAggregateReadDenialKind::WorkLimitExceeded
                    );
                    successor(
                        execution,
                        candidate,
                        birth(&world, execution, &["owned-output"]),
                        vec![create("owned-output")],
                    )
                }),
            )
            .unwrap();
    }
}
