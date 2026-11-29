use crate::domain_computation::primary_graph::tests::application_query::root_selection::*;
use worth_query_declaration::facade::application_schema::fragment::select_field;

#[test]
fn empty_path_union_stales_when_a_matching_edge_is_inserted() {
    let host_request = worth_query_testkit_execution_primary_graph_application_attempt_2::test_request_policy::serial_request();
    let request_execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let request = worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope();
    let external = world.authenticate("alice", Duration::from_secs(60), &request);
    let principal = world
        .application
        .with_host_advancement(|phase| {
            world
                .selected_product(&(phase).test_host_request_for_test())
                .resolve_authenticated_principal(
                    &phase,
                    &world.binding,
                    &external,
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap()
        })
        .expect("the fixture read owns its installed host call");
    let account = world
        .application
        .with_host_advancement(|phase| {
            world
                .selected_product(&(phase).test_host_request_for_test())
                .resolve_entity(
                    &phase,
                    select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
                    "open".to_string(),
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap()
        })
        .expect("the fixture read owns its installed host call");
    let query = world
        .application
        .installed_schema()
        .certification_query(CrossRootQuery::reference())
        .unwrap();
    let graph = (*world.application.runtime_for_test())
        .primary_graph_for_test()
        .unwrap();
    let primary_kind = *(*graph
        .layout_for_test())
        .relation(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPrimaryActivity::reference().name())
        .unwrap()
        .kind_for_test();
    let selected = world
        .application
        .with_host_advancement(|phase| {
            world.selected_product(&(phase).test_host_request_for_test())
        })
        .expect("the fixture read owns its installed host call");
    let (relations, primary_target) = world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            graph
                .integration_handle_for_test()
                .with_runtime(request_execution, |runtime| {
                    let primary_target = runtime
                        .read_truth()
                        .visible_relations_of_kind(
                            &host_custody.borrowed_request_for_test(),
                            primary_kind,
                            selected.application_basis_for_test().snapshot_handle().version_id(),
                        )
                        .expect("fixture read request remains live")
                        .into_iter()
                        .find(|relation| relation.source == account.entity_id_for_test())
                        .unwrap()
                        .target;
                    let relations = [
                        worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPrimaryActivity::reference().name(),
                        worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountSecondaryActivity::reference().name(),
                        worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountAllActivity::reference().name(),
                    ]
                    .into_iter()
                    .flat_map(|name| {
                        let kind = *(*graph.layout_for_test()).relation(name).unwrap().kind_for_test();
                        runtime
                            .read_truth()
                            .visible_relations_of_kind(
                                &host_custody.borrowed_request_for_test(),
                                kind,
                                selected.application_basis_for_test().snapshot_handle().version_id(),
                            )
                            .expect("fixture read request remains live")
                            .into_iter()
                            .filter(|relation| relation.source == account.entity_id_for_test())
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>();
                    (relations, primary_target)
                })
        })
        .expect("the fixture read owns its installed host call");
    assert_eq!(relations.len(), 4);
    drop(selected);
    let mut deletion = WorkerIntentBatch::new("empty-path-set");
    for relation in relations {
        deletion = deletion.push(MutationIntent::Relation(RelationMutationIntent::Delete(
            DeleteRelationIntent {
                relation_id: relation.relation_id,
            },
        )));
    }
    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::product_publication::publish_relational_mutation(
                &host_custody.borrowed_request_for_test(),
                &world,
                deletion,
            )
        })
        .expect("the fixture read owns its installed host call");
    let access = WorthQueryApplicationQueryAccessContext::new(&principal, &account);
    let empty = world
        .application
        .with_host_advancement(|phase| {
            world
                .application
                .execute_application_query_one_shot(
                    &phase,
                    world
                        .selected_product(&(phase).test_host_request_for_test())
                        .admit_application_query(
                            &phase,
                            &query,
                            &access,
                            ApplicationQueryParameterSet::new(),
                            current_controls(&request),
                        )
                        .unwrap(),
                )
                .unwrap()
        })
        .expect("the fixture read owns its installed host call");
    assert!(empty.rows().is_empty());
    assert!(empty.observed_sources().is_empty());
    let source = empty.result_set_observation().selection_for_test();
    assert_eq!(source.adjacencies.len(), 3);
    let observed = source
        .adjacencies
        .iter()
        .find(|adjacency| (*adjacency.relation_kind_for_test()) == primary_kind)
        .unwrap();
    let fact = WorthQueryApplicationObservedFact::SourceAdjacencyRevision {
        relation_kind: (*observed.relation_kind_for_test()),
        anchor: (*observed.anchor_for_test()),
        direction: observed.direction,
        native_revision: (*observed.native_revision_for_test()),
        comparison_work_limit: (*observed.comparison_work_limit_for_test()),
        endpoints: worth_query_execution::facade::domain_computation::WorthQueryApplicationSourceAdjacencyEndpoints::from_observed(&(Vec::new()), worth_execution::ExecutionAllocationPolicy::SystemAllocation, None).unwrap(),
    };
    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::product_publication::publish_relational_mutation(
                &host_custody.borrowed_request_for_test(),
                &world,
                WorkerIntentBatch::new("insert-matching-path").push(MutationIntent::Create(
                    CreateIntent::Relation(RelationSpec {
                        partition_id: PartitionId::main(),
                        kind_id: primary_kind,
                        client_key: ClientKey::raw("new-primary-path"),
                        source: EntityReference::Existing(account.entity_id_for_test()),
                        target: EntityReference::Existing(primary_target),
                        fields: AspectFieldPatch::default(),
                    }),
                )),
            )
        })
        .expect("the fixture read owns its installed host call");
    let current = world
        .application
        .with_host_advancement(|phase| {
            world.selected_product(&(phase).test_host_request_for_test())
        })
        .expect("the fixture read owns its installed host call");
    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            assert!(!graph.integration_handle_for_test().with_runtime(
                request_execution,
                |runtime| {
                    fact.source_currentness_in_for_test(
                        runtime,
                        &host_custody.borrowed_request_for_test(),
                        current.application_basis_for_test().snapshot_handle(),
                    )
                    .unwrap()
                    .unwrap()
                    .movement_for_test()
                        == Movement::Unmoved
                }
            ))
        })
        .expect("the fixture read owns its installed host call");
    let matching = world
        .application
        .with_host_advancement(|phase| {
            world
                .application
                .execute_application_query_one_shot(
                    &phase,
                    current
                        .admit_application_query(
                            &phase,
                            &query,
                            &access,
                            ApplicationQueryParameterSet::new(),
                            current_controls(&request),
                        )
                        .unwrap(),
                )
                .unwrap()
        })
        .expect("the fixture read owns its installed host call");
    assert_eq!(matching.rows().len(), 1);
    assert_ne!(
        empty
            .result_set_observation()
            .idempotency_identity_for_test(),
        matching
            .result_set_observation()
            .idempotency_identity_for_test()
    );
}

#[test]
fn root_window_source_retains_ordering_revisions_for_excluded_rows() {
    use super::declared_root_paths_retain_per_row_native_witnesses::party::alice_and_open_account;
    use std::num::NonZeroUsize;
    use worth_query_execution::facade::primary_graph::WorthQueryApplicationRootWindow;
    use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope;

    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let request = live_scope();
    let (principal, account) = alice_and_open_account(&world, &request);
    let access = WorthQueryApplicationQueryAccessContext::new(&principal, &account);
    let query = world
        .application
        .installed_schema()
        .certification_query(CrossRootQuery::reference())
        .unwrap();
    let read = |window: Option<WorthQueryApplicationRootWindow>| {
        world
            .application
            .with_host_advancement(|phase| {
                let plan = world
                    .selected_product(&phase.test_host_request_for_test())
                    .admit_application_query(
                        &phase,
                        &query,
                        &access,
                        ApplicationQueryParameterSet::new(),
                        current_controls(&request),
                    )
                    .unwrap();
                let plan = match window {
                    Some(window) => plan.with_root_window(window),
                    None => plan,
                };
                world
                    .application
                    .execute_application_query_one_shot(&phase, plan)
                    .unwrap()
            })
            .unwrap()
    };
    let full = read(None);
    let assert_page = |window, returned_sequence, excluded: usize| {
        let page = read(Some(window));
        let [row] = page.rows() else {
            panic!("expected one row");
        };
        assert_eq!(row.sequence(), returned_sequence);
        let expected = full.observed_sources()[excluded]
            .footprint_for_test()
            .aspects_for_test()
            .iter()
            .find(|field| field.field.as_str() == "ActivitySequence")
            .unwrap();
        assert!(expected.native_revision.is_some());
        let source = page.result_set_observation().selection_for_test();
        assert!(source.aspects.contains(expected));
    };
    let width = NonZeroUsize::MIN;
    let first = WorthQueryApplicationRootWindow::first(width);
    assert_page(first.clone(), 11, 1);
    let after = first.take_progress().unwrap().into_next().unwrap();
    assert_page(WorthQueryApplicationRootWindow::after(after, width), 22, 0);
}
