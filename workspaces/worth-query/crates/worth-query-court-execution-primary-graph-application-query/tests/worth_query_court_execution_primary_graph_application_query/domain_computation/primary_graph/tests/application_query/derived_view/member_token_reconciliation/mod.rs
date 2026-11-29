use worth_query_declaration::facade::application_schema::fragment::select_field;
use crate::domain_computation::primary_graph::tests::application_query::derived_view::*;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::PublicAccountMembershipQuery;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::application_queries::public_membership::PublicAccountMembershipResult;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::PublicScopedAccountSummaryQuery;

#[test]
fn changed_member_token_for_same_entity_refreshes_entry_and_duplicate_members_fail_closed() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let request = live_scope();
    let external = world.authenticate("alice", Duration::from_secs(60), &request);
    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            let borrowed_execution = host_custody.borrowed_request_for_test();
            let request_execution = &borrowed_execution;
            let selected = world.selected_product(
                &(host_custody.phase_for_application_for_test(&world.application)).test_host_request_for_test(),
            );
            let membership_query = world
                .application
                .installed_schema()
                .certification_query(PublicAccountMembershipQuery::reference())
                .unwrap();
            let entry_query = world
                .application
                .installed_schema()
                .certification_query(PublicScopedAccountSummaryQuery::reference())
                .unwrap();
            let view = world
                .application
                .open_managed_derived_collection_pair(
                    &ApplicationDerivedViewDefinition::new(
                        "reconciled-token",
                        PublicAccountMembershipQuery::reference(),
                        ApplicationDerivedViewLimits::bounded(8, 65_536),
                    ),
                    &membership_query,
                    &entry_query,
                    &entry_query,
                    selected.product(),
                )
                .unwrap();
            let read_membership = || {
                let current = world.selected_product(
                    &(host_custody.phase_for_application_for_test(&world.application)).test_host_request_for_test(),
                );
                let principal = current
                    .resolve_authenticated_principal(
                        &host_custody.phase_for_application_for_test(&world.application),
                        &world.binding,
                        &external,
                        &request,
                        WorthQueryPrincipalResolutionMode::Ordinary,
                    )
                    .unwrap();
                let scope = current
                    .resolve_entity(
                        &host_custody.phase_for_application_for_test(&world.application),
                        select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
                        "open".to_string(),
                        &request,
                        WorthQueryPrincipalResolutionMode::Ordinary,
                    )
                    .unwrap();
                let access = WorthQueryApplicationQueryAccessContext::new(&principal, &scope);
                world
                    .application
                    .execute_application_query_one_shot(
                        &host_custody.phase_for_application_for_test(&world.application),
                        current
                            .admit_application_query(
                                &host_custody.phase_for_application_for_test(&world.application),
                                &membership_query,
                                &access,
                                ApplicationQueryParameterSet::new(),
                                current_controls(&request),
                            )
                            .unwrap(),
                    )
                    .unwrap()
            };
            let read_entry = |token: &str| {
                let current = world.selected_product(
                    &(host_custody.phase_for_application_for_test(&world.application)).test_host_request_for_test(),
                );
                let principal = current
                    .resolve_authenticated_principal(
                        &host_custody.phase_for_application_for_test(&world.application),
                        &world.binding,
                        &external,
                        &request,
                        WorthQueryPrincipalResolutionMode::Ordinary,
                    )
                    .unwrap();
                let scope = current
                    .resolve_entity(
                        &host_custody.phase_for_application_for_test(&world.application),
                        select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
                        token.split('-').next().unwrap().to_string(),
                        &request,
                        WorthQueryPrincipalResolutionMode::Ordinary,
                    )
                    .unwrap();
                let access = WorthQueryApplicationQueryAccessContext::new(&principal, &scope);
                world
                    .application
                    .execute_application_query_one_shot(
                        &host_custody.phase_for_application_for_test(&world.application),
                        current
                            .admit_application_query(
                                &host_custody.phase_for_application_for_test(&world.application),
                                &entry_query,
                                &access,
                                ApplicationQueryParameterSet::new(),
                                current_controls(&request),
                            )
                            .unwrap(),
                    )
                    .map_err(|_| WorthQueryManagedDerivedViewDenial::QueryExecutionDenied)
            };
            let members = |row: &PublicAccountMembershipResult| {
                row.members
                    .iter()
                    .map(|root| (*root, row.tag.clone()))
                    .collect::<Vec<_>>()
            };
            let membership = read_membership();
            let pair_principal = selected
                .resolve_authenticated_principal(
                    &host_custody.phase_for_application_for_test(&world.application),
                    &world.binding,
                    &external,
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let pair_scope = selected
                .resolve_entity(
                    &host_custody.phase_for_application_for_test(&world.application),
                    select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
                    "open".to_string(),
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let pair_access =
                WorthQueryApplicationQueryAccessContext::new(&pair_principal, &pair_scope);
            let keys = world
                .application
                .reconstruct_managed_derived_collection_pair(
                    *request_execution,
                    &view,
                    selected.product(),
                    &membership,
                    members,
                    |_: &String| {
                        let first = selected
                            .retain_selection_for_test(request_execution)
                            .unwrap()
                            .admit_application_query(
                                &host_custody.phase_for_application_for_test(&world.application),
                                &entry_query,
                                &pair_access,
                                ApplicationQueryParameterSet::new(),
                                current_controls(&request),
                            )
                            .unwrap();
                        let second = selected
                            .retain_selection_for_test(request_execution)
                            .unwrap()
                            .admit_application_query(
                                &host_custody.phase_for_application_for_test(&world.application),
                                &entry_query,
                                &pair_access,
                                ApplicationQueryParameterSet::new(),
                                current_controls(&request),
                            )
                            .unwrap();
                        Ok(WorthQueryDerivedPairReadPlans::new(first, second))
                    },
                    |row| row.status().to_string(),
                    |row| row.status().to_string(),
                    |_, body| SceneLabel(body.label().to_string()),
                )
                .unwrap();
            let key = keys[0].clone();
            let old = world
                .application
                .observe_managed_derived_view(&view)
                .unwrap()
                .get(&key)
                .unwrap()
                .unwrap();
            let denied = world
                .application
                .reconstruct_managed_derived_collection_pair(
                    *request_execution,
                    &view,
                    selected.product(),
                    &membership,
                    members,
                    |_: &String| {
                        let first = selected
                            .retain_selection_for_test(request_execution)
                            .unwrap()
                            .admit_application_query(
                                &host_custody.phase_for_application_for_test(&world.application),
                                &entry_query,
                                &pair_access,
                                ApplicationQueryParameterSet::new(),
                                current_controls(&request),
                            )
                            .unwrap();
                        let second = selected
                            .retain_selection_for_test(request_execution)
                            .unwrap()
                            .admit_application_query(
                                &host_custody.phase_for_application_for_test(&world.application),
                                &entry_query,
                                &pair_access,
                                ApplicationQueryParameterSet::new(),
                                current_controls(&request),
                            )
                            .unwrap();
                        let pair = WorthQueryDerivedPairReadPlans::new(first, second);
                        Err::<(), _>(WorthQueryManagedDerivedViewDenial::QueryExecutionDenied)
                            .and(Ok(pair))
                    },
                    |row| row.status().to_string(),
                    |row| row.status().to_string(),
                    |_, body| SceneLabel(body.label().to_string()),
                );
            assert_eq!(
                denied.err(),
                Some(WorthQueryManagedDerivedViewDenial::QueryExecutionDenied)
            );
            assert!(std::sync::Arc::ptr_eq(
                &old,
                &world
                    .application
                    .observe_managed_derived_view(&view)
                    .unwrap()
                    .get(&key)
                    .unwrap()
                    .unwrap()
            ));
            let graph = (*world.application.runtime_for_test()).primary_graph_for_test().unwrap();
            let tag_field = select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountMembership, "AccountMembershipTag");
            let tag_locator = (*graph
                .layout_for_test())
                .field_locator_for_test(tag_field.entity(), tag_field.aspect(), tag_field.field())
                .unwrap()
                .clone();
            let prepared = graph.managed_derived_views_for_test().prepare_publication_for_test(
                publication_basis(selected.product()),
                &[ViewChange::Aspect(
                    key.root(),
                    tag_locator.aspect().aspect_key().clone(),
                )],
                100_000,
            );
            let fields = AspectFieldPatch::from(BTreeMap::from([(
                tag_locator,
                StringApplicationValueBinding::encode(&"open-v2".to_string()).unwrap(),
            )]));
            worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::product_publication::publish_relational_mutation(
                &host_custody.borrowed_request_for_test(),
                &world,
                WorkerIntentBatch::new("member-token-change").push(MutationIntent::Entity(
                    EntityMutationIntent::UpdateFields(UpdateEntityFieldsIntent {
                        entity_id: key.root(),
                        fields: fields.into(),
                    }),
                )),
            );
            let after = world.selected_product(
                &(host_custody.phase_for_application_for_test(&world.application)).test_host_request_for_test(),
            );
            prepared.apply(after.product().selected_commit());
            let current = read_membership();
            let mut denied_reads = 0;
            let duplicate = world
                .application
                .reconcile_managed_derived_collection_pair_lazy(
                    &view,
                    after.product(),
                    &current,
                    |row: &PublicAccountMembershipResult| {
                        row.members
                            .iter()
                            .flat_map(|root| [(*root, row.tag.clone()), (*root, row.tag.clone())])
                            .collect()
                    },
                    |token| {
                        denied_reads += 1;
                        read_entry(token)
                    },
                    |row| read_entry(row.status()),
                    |row| row.status().to_string(),
                    |row| row.status().to_string(),
                    |_, body| SceneLabel(body.label().to_string()),
                );
            assert_eq!(
                duplicate.err(),
                Some(WorthQueryManagedDerivedViewDenial::IncompleteDependencies)
            );
            assert_eq!(denied_reads, 0);
            let mut token_reads = 0;
            let changed = world
                .application
                .reconcile_managed_derived_collection_pair_lazy(
                    &view,
                    after.product(),
                    &current,
                    members,
                    |token| {
                        token_reads += 1;
                        read_entry(token)
                    },
                    |row| read_entry(row.status()),
                    |row| row.status().to_string(),
                    |row| row.status().to_string(),
                    |_, body| SceneLabel(body.label().to_string()),
                )
                .unwrap();
            assert_eq!(
                (
                    token_reads,
                    changed.refreshed_entries(),
                    changed.retained_entries()
                ),
                (1, 1, 0)
            );
            assert!(!std::sync::Arc::ptr_eq(
                &old,
                &world
                    .application
                    .observe_managed_derived_view(&view)
                    .unwrap()
                    .get(&key)
                    .unwrap()
                    .unwrap()
            ));
        })
        .expect("the fixture block owns its installed host call")
}
