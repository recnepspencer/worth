//! A successor round retracts its chain over a candidate whose aggregate
//! owner projects derived graph laws: another chain's `uses` link to a
//! record the round re-creates may not fail that projection mid-round, and
//! one to a record the round drops still refuses `RetiredReference`.
use super::multi_chain::{outputs_of, round, two_routes};
use super::*;

fn linked_rounds(
    world: &World,
    execution: &ExecutionRequest<'_, '_>,
    candidate: &mut Candidate<'_>,
) -> Result<(EntityId, EntityId), Failure> {
    round(world, execution, candidate, 0, &["b"], Vec::new())?;
    let b = outputs_of(candidate, execution, world, "owned")?[0];
    let uses = WorkerIntentBatch::new("uses").push(MutationIntent::Create(CreateIntent::Relation(
        RelationSpec {
            partition_id: PartitionId::main(),
            kind_id: USES,
            client_key: ClientKey::raw("y-uses-b"),
            source: EntityReference::Created(target("y")),
            target: EntityReference::Existing(b),
            fields: AspectFieldPatch::default(),
        },
    )));
    round(world, execution, candidate, 1, &["y"], vec![uses])?;
    let y = outputs_of(candidate, execution, world, "second")?[0];
    Ok((y, b))
}

#[test]
fn unfiltered_collection_refuses_links_to_unavailable_chain_pin_targets() {
    use worth_relational::facade::runtime::{
        QueryCollectionScope, QueryPlanDenial, QueryRelatedPolarity, QueryRelatedPredicate,
        QueryRowPredicate, RelationalAdjacencyDirection, RelationalQueryPlan,
    };
    run_with(
        |execution| two_routes(World::with_derived_law(execution)),
        false,
        &|world, execution, candidate| {
            let (y, b) = linked_rounds(world, execution, candidate)?;
            let raw = candidate.pin_source(execution)?;
            for polarity in [
                QueryRelatedPolarity::Exists,
                QueryRelatedPolarity::NotExists,
            ] {
                let terms = [QueryRelatedPredicate {
                    max_related: None,
                    relation_kind: USES,
                    direction: RelationalAdjacencyDirection::Outgoing,
                    polarity,
                    target_kind: KindId(1),
                    target: QueryRowPredicate::default(),
                }];
                let candidates = [y];
                let plan = || RelationalQueryPlan {
                    scope: QueryCollectionScope {
                        candidates: &candidates,
                        kind: KindId(1),
                        predicate: QueryRowPredicate::default(),
                        related: &terms,
                        relation_fields: &[],
                    },
                    ordering: None,
                    window: None,
                    admit_work: None,
                };
                let live = raw.execute_query_plan(plan(), execution).unwrap();
                let expected = (polarity == QueryRelatedPolarity::Exists).then_some(y);
                assert_eq!(live.rows().map(|row| row.entity).next(), expected);
                let retracted = candidate.pin_chain(execution, 0)?;
                let overlay = retracted.coupled_chain_overlay().unwrap();
                assert_eq!(overlay.unavailable_entity(), None);
                assert!(matches!(
                    retracted.execute_query_plan(plan(), execution),
                    Err(QueryPlanDenial::Unavailable)
                ));
                assert_eq!(overlay.unavailable_entity(), Some(b));
            }
            Ok(())
        },
    )
    .unwrap();
}

/// Chain 0 creates `b`; chain 1 creates `y` with a `uses` link to `b`; then,
/// with `second`, chain 0's next round creates `second`.
fn relinked(second: Option<&'static [&'static str]>) -> Result<Run, TransactionCommitError> {
    run_with(
        |execution| two_routes(World::with_derived_law(execution)),
        false,
        &|world, execution, candidate| {
            let (y, b) = linked_rounds(world, execution, candidate)?;
            let retracted = candidate.pin_chain(execution, 0)?;
            let stop = retracted
                .complete_relation_walk(
                    execution,
                    PinnedStructuralWalkScope::new(
                        &[y],
                        KindId(1),
                        USES,
                        worth_foundational::facade::RelationDirection::Forward,
                    ),
                )
                .unwrap_err();
            assert_eq!(
                stop.kind,
                PinnedStructuralWalkDenialKind::EndpointUnavailable
            );
            assert_eq!(stop.endpoint, Some(b));
            assert_eq!(
                retracted
                    .coupled_chain_overlay()
                    .unwrap()
                    .unavailable_entity(),
                Some(b)
            );
            match second {
                Some(keys) => round(world, execution, candidate, 0, keys, Vec::new()),
                None => Ok(()),
            }
        },
    )
}

#[test]
fn a_round_re_creating_a_record_another_chain_links_commits() {
    let chains = relinked(Some(&["b"])).expect("b keeps its identity, so y's link holds");
    let head = relinked(None).unwrap();
    assert_eq!(
        chains.outputs["b"], head.outputs["b"],
        "b keeps its identity"
    );
    assert_eq!(chains.observed, head.observed);
}

#[test]
fn a_round_dropping_a_record_another_chain_links_is_a_retired_reference() {
    let cause = refusal(relinked(Some(&["c"])).err().expect("y still links b"));
    assert_eq!(cause, postponed(Reason::RetiredReference));
}

#[test]
fn a_chain_pin_uses_the_retracted_graph_for_derived_adjacency_and_count() {
    use worth_relational::facade::schema::DerivedRelationIdentity;
    run_with(
        |execution| two_routes(World::with_derived_law(execution)),
        false,
        &|world, execution, candidate| {
            let uses = |key, target| {
                MutationIntent::Create(CreateIntent::Relation(RelationSpec {
                    partition_id: PartitionId::main(),
                    kind_id: USES,
                    client_key: ClientKey::raw(key),
                    source: EntityReference::Existing(world.source),
                    target,
                    fields: AspectFieldPatch::default(),
                }))
            };
            round(
                world,
                execution,
                candidate,
                0,
                &["owned-row"],
                vec![WorkerIntentBatch::new("own-uses").push(uses(
                    "own-uses",
                    EntityReference::Created(target("owned-row")),
                ))],
            )?;
            round(
                world,
                execution,
                candidate,
                1,
                &["peer-row"],
                vec![WorkerIntentBatch::new("peer-uses")
                    .push(uses("peer-uses", EntityReference::Existing(world.carrier)))],
            )?;
            let raw = candidate.pin_source(execution)?;
            let served = candidate.pin_chain(execution, 0)?;
            let schema = raw.schema().resolve_relation(USES).unwrap();
            let handle = raw
                .schema()
                .derived_relation(&DerivedRelationIdentity {
                    schema: schema.schema_id,
                    version: schema.schema_version_id,
                    name: "used-by".into(),
                })
                .unwrap();
            assert_eq!(
                raw.derived_relation_count(execution, &handle, world.source, None)
                    .unwrap(),
                2
            );
            assert_eq!(
                served
                    .derived_relation_count(execution, &handle, world.source, None)
                    .unwrap(),
                1
            );
            let outgoing = served
                .derived_relations_from(execution, &handle, world.source, None)
                .unwrap();
            assert_eq!(outgoing.data().endpoints(), &[world.carrier.into()]);
            let reverse = served
                .derived_source(
                    execution,
                    &handle,
                    world.carrier,
                    DerivedRelationReadShape::Adjacency { reverse: true },
                    None,
                )
                .unwrap();
            assert_eq!(reverse.data().endpoints(), &[world.source.into()]);
            assert!(matches!(
                served.derived_relation_count(execution, &handle, world.source, Some(0)),
                Err(DerivedRelationReadDenial::Definition(
                    worth_relational::facade::schema::DerivedRelationDenial::WorkBudgetExceeded
                ))
            ));
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn a_chain_pin_projects_aggregate_and_managed_rows_over_the_same_image() {
    run_with(
        |execution| two_routes(World::with_coupled_graph_reads(execution)),
        false,
        &|world, execution, candidate| {
            round(
                world,
                execution,
                candidate,
                0,
                &["own"],
                vec![
                    WorkerIntentBatch::new("owns-use").push(MutationIntent::Create(
                        CreateIntent::Relation(RelationSpec {
                            partition_id: PartitionId::main(),
                            kind_id: USES,
                            client_key: ClientKey::raw("source-uses-own"),
                            source: EntityReference::Existing(world.source),
                            target: EntityReference::Created(target("own")),
                            fields: AspectFieldPatch::default(),
                        }),
                    )),
                ],
            )?;
            let raw = candidate.pin_source(execution)?;
            let served = candidate.pin_chain(execution, 0)?;
            let root = world.source;
            let definition = COMPONENTS;
            let aggregate = |pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>| {
                pin.read_aggregate(
                    execution,
                    PinnedAggregateReadScope::for_definition(definition, root),
                )
                .unwrap()
            };
            assert_eq!(aggregate(&raw).len(), 2);
            let served_group = aggregate(&served);
            assert_eq!(served_group.len(), 1);
            assert!(served_group.contains(root));
            let projected = served
                .read_projected_aggregate(
                    execution,
                    PinnedAggregateReadScope::for_member_definition(definition, root.into()),
                )
                .unwrap();
            assert_eq!(projected.len(), 1);
            assert!(projected.contains(&root.into()));
            let program = world.managed_source.as_ref().unwrap();
            for (pin, expected) in [(&raw, 1), (&served, 0)] {
                let loan = candidate
                    .read_managed_source_at(execution, program, root, pin)
                    .unwrap();
                let rows = loan.rows(*execution).unwrap();
                let acquired = rows.acquire_all().unwrap();
                assert_eq!(rows.occurrences(&acquired).unwrap().len(), expected);
                assert!(loan.candidate_pin().same_applied_read(pin));
            }
            Ok(())
        },
    )
    .unwrap();
}
