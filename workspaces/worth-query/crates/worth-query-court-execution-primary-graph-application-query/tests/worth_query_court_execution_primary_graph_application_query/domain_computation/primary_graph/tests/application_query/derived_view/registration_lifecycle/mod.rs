pub use crate::domain_computation::primary_graph::tests::application_query::derived_view::*;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use super::super::disclosure_noninterference::lane_observation::installed_governed_query;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::{
    capability_world_installation::installed_capability_live_world, GovernedLiveAccountActivityQuery,
};

#[test]
fn governed_query_cannot_open_a_persistent_view_without_read_reauthorization() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let query = installed_query(&world);
    let definition = ApplicationDerivedViewDefinition::new(
        "governed-account",
        AccountSummaryQuery::reference(),
        ApplicationDerivedViewLimits::bounded(8, 4096),
    );
    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();

            let selected = world.selected_product(
                &(host_custody.phase_for_application_for_test(&world.application))
                    .test_host_request_for_test(),
            );
            let denial = world
                .application
                .open_managed_derived_view::<_, _, _, _, SceneLabel>(
                    &definition,
                    &query,
                    selected.product(),
                )
                .err();
            assert_eq!(
                denial,
                Some(WorthQueryManagedDerivedViewDenial::AuthorizationRequired)
            );
        })
        .expect("the fixture block owns its installed host call")
}

#[test]
fn public_read_with_governed_disclosure_cannot_open_a_persistent_view() {
    use worth_query_declaration::facade::application_query::ApplicationQueryDisclosurePosture;
    use worth_query_installation::facade::WorthQueryInstalledApplicationQueryAuthorization;

    let world = installed_capability_live_world();
    let governed = installed_governed_query(&world);
    assert!(matches!(
        governed.authorization(),
        WorthQueryInstalledApplicationQueryAuthorization::Public
    ));
    assert_eq!(
        governed.disclosure().posture(),
        ApplicationQueryDisclosurePosture::Governed
    );
    let public = installed_ordered_query(&world);
    let limits = ApplicationDerivedViewLimits::bounded(8, 4096);
    let governed_definition = ApplicationDerivedViewDefinition::new(
        "governed-account",
        GovernedLiveAccountActivityQuery::reference(),
        limits,
    );
    let public_definition = ApplicationDerivedViewDefinition::new(
        "public-account",
        OrderedAccountSummaryQuery::reference(),
        limits,
    );
    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            let selected = world.selected_product(
                &(host_custody.phase_for_application_for_test(&world.application))
                    .test_host_request_for_test(),
            );
            let product = selected.product();
            let application = &world.application;
            let membership = application.open_managed_derived_view::<_, _, _, _, SceneLabel>(
                &governed_definition,
                &governed,
                product,
            );
            let entry = application
                .open_managed_derived_collection::<_, _, _, _, _, _, _, _, SceneLabel>(
                    &public_definition,
                    &public,
                    &governed,
                    product,
                );
            let expected = Some(WorthQueryManagedDerivedViewDenial::AuthorizationRequired);
            assert_eq!(membership.err(), expected);
            assert_eq!(entry.err(), expected);
        })
        .expect("the fixture block owns its installed host call");
}

#[test]
fn prepared_view_publication_preserves_unaffected_arc_and_colds_membership_change() {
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

            let selected = world.selected_product(
                &(host_custody.phase_for_application_for_test(&world.application)).test_host_request_for_test(),
            );
            let principal = selected
                .resolve_authenticated_principal(
                    &host_custody.phase_for_application_for_test(&world.application),
                    &world.binding,
                    &external,
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let open = selected
                .resolve_entity(
                    &host_custody.phase_for_application_for_test(&world.application),
                    select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
                    "open".to_string(),
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let unrelated = selected
                .resolve_entity(
                    &host_custody.phase_for_application_for_test(&world.application),
                    select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
                    "unrelated".to_string(),
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let query = installed_ordered_query(&world);
            let view = world
                .application
                .open_managed_derived_view(
                    &ApplicationDerivedViewDefinition::new(
                        "selective-scene",
                        OrderedAccountSummaryQuery::reference(),
                        ApplicationDerivedViewLimits::bounded(8, 16_384),
                    ),
                    &query,
                    selected.product(),
                )
                .unwrap();
            let access = WorthQueryApplicationQueryAccessContext::new(&principal, &open);
            let result = world
                .application
                .execute_application_query_one_shot(
                    &host_custody.phase_for_application_for_test(&world.application),
                    selected
                        .admit_application_query(
                            &host_custody.phase_for_application_for_test(&world.application),
                            &query,
                            &access,
                            ApplicationQueryParameterSet::new()
                                .bind(status_parameter(), "open".to_string())
                                .unwrap(),
                            current_controls(&request),
                        )
                        .unwrap(),
                )
                .unwrap();
            let key = result.observed_sources()[0].managed_derived_view_key();
            let retained_product = world.selected_product(
                &(host_custody.phase_for_application_for_test(&world.application)).test_host_request_for_test(),
            );
            assert_eq!(open.entity_id_for_test(), key.root());
            world
                .application
                .reconstruct_managed_derived_view(
                    &view,
                    retained_product.product(),
                    &result,
                    |row| SceneLabel(row.label().to_string()),
                )
                .unwrap();
            let original = world
                .application
                .observe_managed_derived_view(&view)
                .unwrap()
                .get(&key)
                .unwrap()
                .unwrap();
            let graph = (*world.application.runtime_for_test()).primary_graph_for_test().unwrap();
            let field = select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountLabel");
            let locator = (*graph
                .layout_for_test())
                .field_locator_for_test(field.entity(), field.aspect(), field.field())
                .unwrap()
                .clone();
            let change_label = |entity_id, label: &str| {
                let fields = AspectFieldPatch::from(BTreeMap::from([(
                    locator.clone(),
                    StringApplicationValueBinding::encode(&label.to_string()).unwrap(),
                )]));
                worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::product_publication::publish_relational_mutation(
                    &host_custody.borrowed_request_for_test(),
                    &world,
                    WorkerIntentBatch::new("view-selective-change").push(MutationIntent::Entity(
                        EntityMutationIntent::UpdateFields(UpdateEntityFieldsIntent {
                            entity_id,
                            fields: fields.into(),
                        }),
                    )),
                );
            };
            let prepared = graph.managed_derived_views_for_test().prepare_publication_for_test(
                publication_basis(retained_product.product()),
                &[ViewChange::Aspect(
                    unrelated.entity_id_for_test(),
                    locator.aspect().aspect_key().clone(),
                )],
                100_000,
            );
            change_label(unrelated.entity_id_for_test(), "other-changed");
            let after = world.selected_product(
                &(host_custody.phase_for_application_for_test(&world.application)).test_host_request_for_test(),
            );
            prepared.apply(after.product().selected_commit());
            let retained = world
                .application
                .observe_managed_derived_view(&view)
                .unwrap()
                .get(&key)
                .unwrap()
                .unwrap();
            assert!(std::sync::Arc::ptr_eq(&original, &retained));

            let prepared = graph.managed_derived_views_for_test().prepare_publication_for_test(
                publication_basis(after.product()),
                &[ViewChange::Aspect(
                    open.entity_id_for_test(),
                    locator.aspect().aspect_key().clone(),
                )],
                100_000,
            );
            change_label(open.entity_id_for_test(), "primary-changed");
            let after = world.selected_product(
                &(host_custody.phase_for_application_for_test(&world.application)).test_host_request_for_test(),
            );
            prepared.apply(after.product().selected_commit());
            assert_eq!(
                world
                    .application
                    .observe_managed_derived_view(&view)
                    .unwrap()
                    .get(&key)
                    .err(),
                Some(WorthQueryManagedDerivedViewDenial::ColdReconstructionRequired)
            );
        })
        .expect("the fixture block owns its installed host call")
}

#[path = "public_query_result_reconstructs_disposable_managed_view_from_ow/mod.rs"]
pub mod public_query_result_reconstructs_disposable_managed_view_from_ow;
