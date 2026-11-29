use crate::domain_computation::primary_graph::tests::application_query::*;
use worth_query_declaration::facade::application_schema::fragment::select_field;

#[test]
fn request_controls_do_not_become_query_or_parameter_identity() {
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
            let execution = &borrowed_execution;
            let principal = world
                .application
                .select_product_branch_for_test(
                    execution,
                    world.application.product_runtime().default_branch_for_test(),
                )
                .expect("the selected product branch remains admitted")
                .resolve_authenticated_principal(
                    &host_custody.phase_for_application_for_test(&world.application),
                    &world.binding,
                    &external,
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let account = world
                .application
                .select_product_branch_for_test(
                    execution,
                    world.application.product_runtime().default_branch_for_test(),
                )
                .expect("the selected product branch remains admitted")
                .resolve_entity(
                    &host_custody.phase_for_application_for_test(&world.application),
                    select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
                    "open".to_string(),
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let query = installed_query(&world);
            let access = WorthQueryApplicationQueryAccessContext::new(&principal, &account);
            let admit = |status: &str, maximum_results: usize| {
                world
                .selected_product(
                    &(host_custody.phase_for_application_for_test(&world.application)).test_host_request_for_test(),
                )
                .admit_application_query(
                    &host_custody.phase_for_application_for_test(&world.application),
                    &query,
                    &access,
                    ApplicationQueryParameterSet::new()
                        .bind(status_parameter(), status.to_string())
                        .expect("fixture query parameter must encode"),
                    worth_query_execution::facade::domain_computation::WorthQueryProductQueryControls::new(NonZeroUsize::new(maximum_results).unwrap(), &request),
                )
            };

            let first = admit("open", 10).unwrap();
            let query_identity = first.query_identity().clone();
            let parameter_identity = *first.parameter_binding_identity();
            assert_eq!(first.controls().maximum_result_count().get(), 10);

            drop(first);

            let changed_controls = admit("open", 9).unwrap();

            assert_eq!(changed_controls.query_identity(), &query_identity);
            assert_eq!(
                changed_controls.parameter_binding_identity(),
                &parameter_identity
            );
            assert_eq!(changed_controls.controls().maximum_result_count().get(), 9);

            drop(changed_controls);

            let changed_parameter = admit("closed", 10).unwrap();

            assert_eq!(changed_parameter.query_identity(), &query_identity);
            assert_ne!(
                changed_parameter.parameter_binding_identity(),
                &parameter_identity
            );
        })
        .expect("the fixture block owns its installed host call")
}
