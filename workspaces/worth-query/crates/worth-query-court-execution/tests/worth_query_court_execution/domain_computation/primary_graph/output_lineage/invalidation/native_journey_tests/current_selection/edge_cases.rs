//! Currentness can move with a retained candidate or with an unposted head.
use super::*;
use worth_relational::facade::transactions::{DeleteRelationIntent, RelationMutationIntent};
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::{
    product_publication::publish_relational_mutation, AccountPrimaryActivity,
};

#[test]
fn a_later_native_head_checks_unposted_product_generations() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    world
        .application
        .with_host_advancement(|phase| {
            let (scope, consumer) = primed_output(&phase, &world);
            install_family(&world);
            let host = phase.test_host_request_for_test();
            let execution = &host.borrowed_request_for_test();
            let graph = world
                .application
                .runtime_for_test()
                .primary_graph_for_test()
                .unwrap();
            let handle = graph.integration_handle_for_test();
            let owner = handle.source_owner_for_test().invalidation_owner_for_test();
            let start = world.selected_product(&host);
            let (answer, facts, upstream) = observe(&world, &phase);
            assert!(answer.is_empty());
            let snapshot = start.application_basis_for_test().snapshot_handle();
            let basis = handle.with_runtime(execution, |runtime| {
                runtime.read_truth().positioned_snapshot(snapshot).unwrap()
            });
            register(owner, Arc::clone(&consumer), facts, &basis, upstream);

            let field = select_field::<_, _, _, String, _, _>(
                ExecutionRecords,
                Account,
                AccountPolicy,
                "AccountLabel",
            );
            let locator = graph
                .layout_for_test()
                .field_locator_for_test(field.entity(), field.aspect(), field.field())
                .unwrap()
                .clone();
            publish_relational_mutation(
                execution,
                &world,
                WorkerIntentBatch::new("advance-selection-head").push(MutationIntent::Entity(
                    EntityMutationIntent::UpdateFields(UpdateEntityFieldsIntent {
                        entity_id: scope,
                        fields: AspectFieldPatch::from(BTreeMap::from([(
                            locator,
                            AspectValue::String(InternedString::Raw("later".to_owned())),
                        )]))
                        .into(),
                    }),
                )),
            );
            let later = world.selected_product(&host);
            let snapshot = later.application_basis_for_test().snapshot_handle();
            let (_, product, _) = world.selected_product(&host).into_parts_for_test();
            handle.with_runtime(execution, |runtime| {
                let head = runtime.read_truth().positioned_snapshot(snapshot).unwrap();
                assert!(head.position() > basis.position());
                let witness = account_witness(execution, &world, runtime, snapshot, scope);
                let verify = || {
                    owner
                        .capture_full_verification_for_test(runtime, snapshot, &head)
                        .unwrap()
                        .verify_root_for_test(execution, &consumer, witness.get())
                        .unwrap()
                };
                assert_eq!(verify(), FullVerificationDecision::Current);
                let member = record_member(
                    &world,
                    execution,
                    runtime,
                    snapshot,
                    product.observation_for_test(),
                    scope,
                    scope,
                    7,
                    Arc::from([WorthQueryApplicationObservedFact::SourceEntity {
                        entity_id: scope,
                    }]),
                );
                assert_eq!(verify(), FullVerificationDecision::Changed);
                owner.retain_output_selection_visibility(head.branch_id(), &member.identity);
                assert!(matches!(
                    currentness(owner, &head, &consumer),
                    SourceSettlementCurrentness::Dirty(_)
                ));
            });
            assert_eq!(observe(&world, &phase).0, [scope]);
        })
        .unwrap();
}

#[test]
fn an_excluded_candidate_can_regain_currentness_without_republication() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    world
        .application
        .with_host_advancement(|phase| {
            let (scope, consumer) = primed_output(&phase, &world);
            install_family(&world);
            let host = phase.test_host_request_for_test();
            let execution = &host.borrowed_request_for_test();
            let graph = world
                .application
                .runtime_for_test()
                .primary_graph_for_test()
                .unwrap();
            let handle = graph.integration_handle_for_test();
            let owner = handle.source_owner_for_test().invalidation_owner_for_test();
            let relation_kind = *graph
                .layout_for_test()
                .relation(AccountPrimaryActivity::reference().name())
                .unwrap()
                .kind_for_test();
            let selected = world.selected_product(&host);
            let other = selected
                .resolve_entity(
                    &phase,
                    select_field::<_, _, _, String, _, _>(
                        ExecutionRecords,
                        Account,
                        AccountPolicy,
                        "AccountStatus",
                    ),
                    "unrelated".to_owned(),
                    &live_scope(),
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap()
                .entity_id_for_test();
            let snapshot = selected.application_basis_for_test().snapshot_handle();
            let (_, product, _) = world.selected_product(&host).into_parts_for_test();

            let retired_relation = handle.with_runtime(execution, |runtime| {
                let head = runtime.read_truth().positioned_snapshot(snapshot).unwrap();
                let existing = runtime
                    .read_truth()
                    .project_snapshot(snapshot)
                    .unwrap()
                    .outgoing_relations_of_kind(execution, scope, relation_kind)
                    .unwrap()
                    .pop()
                    .unwrap();
                let first = record_member(
                    &world,
                    execution,
                    runtime,
                    snapshot,
                    product.observation_for_test(),
                    scope,
                    scope,
                    7,
                    Arc::from([WorthQueryApplicationObservedFact::SourceEntity {
                        entity_id: scope,
                    }]),
                );
                assert!(owner
                    .post_readmitted_chain(runtime, snapshot, &head, &[first])
                    .unwrap());
                // This restored row carries an original negative relation fact.
                // The live relation currently excludes the candidate.
                record_member(
                    &world,
                    execution,
                    runtime,
                    snapshot,
                    product.observation_for_test(),
                    scope,
                    other,
                    8,
                    Arc::from([WorthQueryApplicationObservedFact::Relation {
                        relation_kind,
                        from: scope,
                        to: existing.target,
                        matching_relations: Vec::new(),
                    }]),
                );
                existing.relation_id
            });
            let (answer, facts, upstream) = observe(&world, &phase);
            assert_eq!(answer, [scope]);
            handle.with_runtime(execution, |runtime| {
                let head = runtime.read_truth().positioned_snapshot(snapshot).unwrap();
                let witness = account_witness(execution, &world, runtime, snapshot, scope);
                register(owner, Arc::clone(&consumer), facts, &head, upstream);
                assert_eq!(
                    owner
                        .capture_full_verification_for_test(runtime, snapshot, &head)
                        .unwrap()
                        .verify_root_for_test(execution, &consumer, witness.get())
                        .unwrap(),
                    FullVerificationDecision::Current
                );
            });
            publish_relational_mutation(
                execution,
                &world,
                WorkerIntentBatch::new("restore-negative-selection-support").push(
                    MutationIntent::Relation(RelationMutationIntent::Delete(
                        DeleteRelationIntent {
                            relation_id: retired_relation,
                        },
                    )),
                ),
            );
            let later = world.selected_product(&host);
            let snapshot = later.application_basis_for_test().snapshot_handle();
            handle.with_runtime(execution, |runtime| {
                let head = runtime.read_truth().positioned_snapshot(snapshot).unwrap();
                let witness = account_witness(execution, &world, runtime, snapshot, scope);
                assert_eq!(
                    owner
                        .capture_full_verification_for_test(runtime, snapshot, &head)
                        .unwrap()
                        .verify_root_for_test(execution, &consumer, witness.get())
                        .unwrap(),
                    FullVerificationDecision::Changed
                );
            });
            let mut expected = vec![scope, other];
            expected.sort_unstable();
            assert_eq!(observe(&world, &phase).0, expected);
        })
        .unwrap();
}
