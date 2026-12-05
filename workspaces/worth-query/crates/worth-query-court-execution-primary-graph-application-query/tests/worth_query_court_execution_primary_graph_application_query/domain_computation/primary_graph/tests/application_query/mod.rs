use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_execution::facade::domain_computation::WorthQueryApplicationQueryAccessReceipt;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::authorization_world_installation::AuthorizationWorld;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::{AccountPolicy, ExecutionRecords};
pub use worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::primary_graph::tests::application_query::current_controls;
pub use worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::primary_graph::tests::application_query::installed_forged_selector_query;
pub use worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::primary_graph::tests::application_query::installed_governed_query;
pub use worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::primary_graph::tests::application_query::installed_query;

pub use worth_query_execution::facade::domain_computation::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
pub use std::num::NonZeroUsize;
pub use std::time::Duration;
pub use worth_query_declaration::facade::application_query::ApplicationQueryParameterSet;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::world_installation::installed_authorization_world;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::world_installation::installed_two_principal_authorization_world;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::application_queries::parameter_reference::status_parameter;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountStatus;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::application_queries::AccountSummaryParameters;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountSummaryQuery;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::application_queries::AccountSummaryResult;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ForgedSelectorQuery;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::forged_selector::ForgedSelectorResult;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::GovernedAccountSummaryQuery;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::IdentityExecutionSchema;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::LiveAccountActivityQuery;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::live_account_query::LiveAccountActivityResult;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::NestedAccountQuery;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::nested_account::NestedAccountResult;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::OrderedAccountSummaryQuery;
pub use worth_query_execution::facade::domain_computation::WorthQueryApplicationQueryAccessContext;
pub use worth_query_execution::facade::domain_computation::WorthQueryApplicationQueryAdmissionDenialKind;
pub use worth_query_execution::facade::domain_computation::WorthQueryPrincipalResolutionMode;
#[test]
fn execution_runtime_mints_plan_from_exact_mapped_principal_and_typed_scope() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let request = live_scope();
    let external = world.authenticate("alice", Duration::from_secs(60), &request);
    let principal = world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            world
                .application
                .select_product_branch_for_test(
                    &host_custody.borrowed_request_for_test(),
                    world
                        .application
                        .product_runtime()
                        .default_branch_for_test(),
                )
                .expect("the selected product branch remains admitted")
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
            let host_custody = phase.test_host_request_for_test();
            world
                .application
                .select_product_branch_for_test(
                    &host_custody.borrowed_request_for_test(),
                    world
                        .application
                        .product_runtime()
                        .default_branch_for_test(),
                )
                .expect("the selected product branch remains admitted")
                .resolve_entity(
                    &phase,
                    select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
                    "open".to_string(),
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap()
        })
        .expect("the fixture read owns its installed host call");
    let query = installed_query(&world);
    let access = WorthQueryApplicationQueryAccessContext::new(&principal, &account);

    let plan = world
        .application
        .with_host_advancement(|phase| {
            world
                .selected_product(&(phase).test_host_request_for_test())
                .admit_application_query(
                    &phase,
                    &query,
                    &access,
                    ApplicationQueryParameterSet::new()
                        .bind(status_parameter(), "open".to_string())
                        .unwrap(),
                    current_controls(&request),
                )
                .unwrap()
        })
        .expect("the fixture read owns its installed host call");

    assert_eq!(plan.query_identity(), query.identity());
    assert_eq!(plan.scope().binding_identity(), query.binding_identity());
    assert!(plan.graph_read_plan().is_admitted());
    assert_eq!(plan.graph_work_branch(), plan.basis_identity().branch_id());
    assert_eq!(
        plan.graph_work_principal_entity_id(),
        principal.principal_entity_id_for_test()
    );
    assert_eq!(
        plan.graph_work_scope_entity_id(),
        Some(account.entity_id_for_test())
    );
    assert!(plan.graph_work_runtime_ordinal() > 0);
    assert!(plan.graph_work_managed_run_identity().as_u64() > 0);
    assert!(plan.graph_work_decision_fact_count() > 0);
    assert!(!plan.graph_work_provider().is_empty());

    let result = world
        .application
        .with_host_advancement(|phase| {
            world
                .application
                .execute_application_query_one_shot(&phase, plan)
                .unwrap()
        })
        .expect("the fixture read owns its installed host call");
    assert_eq!(result.rows().len(), 1);
    assert_eq!(result.rows()[0].status(), "open");
    assert_eq!(result.rows()[0].label(), "primary");
    let source = result.observed_sources()[0].footprint_for_test();
    assert_eq!(
        (*source.aspects_for_test()).len(),
        2,
        "each consumed field is recorded once even when both share one aspect"
    );
    assert_eq!(result.receipt().query_identity(), query.identity());
    assert_eq!(result.receipt().projected_record_count(), 1);
    assert_eq!(result.receipt().projected_field_count(), 2);
    assert!(
        result.receipt().reads().field_reads() > result.receipt().projected_field_count(),
        "the root guard reads a field in addition to result projection"
    );
    assert_eq!(result.receipt().reads().index_candidates_examined(), 0);
    assert_eq!(result.receipt().fallback_count(), 0);
    assert_eq!(result.receipt().reads().adjacency_edges_inspected(), 0);
    assert_eq!(result.receipt().per_result_neighbor_lookup_count(), 0);
    assert!(result.receipt().basis_released());
}
#[test]
fn mapped_stranger_cannot_admit_a_valid_foreign_account_scope() {
    let world = installed_two_principal_authorization_world(true);
    let request = live_scope();
    let external = world.authenticate("bob", Duration::from_secs(60), &request);
    let principal = world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            world
                .application
                .select_product_branch_for_test(
                    &host_custody.borrowed_request_for_test(),
                    world
                        .application
                        .product_runtime()
                        .default_branch_for_test(),
                )
                .expect("the selected product branch remains admitted")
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
            let host_custody = phase.test_host_request_for_test();
            world
                .application
                .select_product_branch_for_test(
                    &host_custody.borrowed_request_for_test(),
                    world
                        .application
                        .product_runtime()
                        .default_branch_for_test(),
                )
                .expect("the selected product branch remains admitted")
                .resolve_entity(
                    &phase,
                    select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
                    "open".to_string(),
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap()
        })
        .expect("the fixture read owns its installed host call");
    let query = installed_query(&world);
    let access = WorthQueryApplicationQueryAccessContext::new(&principal, &account);

    let denial = world
        .application
        .with_host_advancement(|phase| {
            world
                .selected_product(&(phase).test_host_request_for_test())
                .admit_application_query(
                    &phase,
                    &query,
                    &access,
                    ApplicationQueryParameterSet::new()
                        .bind(status_parameter(), "open".to_string())
                        .unwrap(),
                    current_controls(&request),
                )
                .err()
                .expect("a mapped stranger must not receive query plan authority")
        })
        .expect("the fixture read owns its installed host call");

    assert_eq!(
        denial.kind(),
        WorthQueryApplicationQueryAdmissionDenialKind::Authorization(
            worth_query_execution::facade::domain_computation::WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::PermissionDenied),
        )
    );
}

/// One admitted and executed public read: its receipt and the backing address
/// of the provider name its graph-work session carried.
fn read_once(world: &AuthorizationWorld) -> (WorthQueryApplicationQueryAccessReceipt, *const u8) {
    let request = live_scope();
    let external = world.authenticate("alice", Duration::from_secs(60), &request);
    world
        .application
        .with_host_advancement(|phase| {
            let selected = world.selected_product(&phase.test_host_request_for_test());
            let principal = selected
                .resolve_authenticated_principal(
                    &phase,
                    &world.binding,
                    &external,
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let account = selected
                .resolve_entity(
                    &phase,
                    select_field::<_, _, _, String, _, _>(
                        ExecutionRecords,
                        Account,
                        AccountPolicy,
                        "AccountStatus",
                    ),
                    "open".to_owned(),
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let query = installed_query(world);
            let access = WorthQueryApplicationQueryAccessContext::new(&principal, &account);
            let plan = selected
                .admit_application_query(
                    &phase,
                    &query,
                    &access,
                    ApplicationQueryParameterSet::new()
                        .bind(status_parameter(), "open".to_owned())
                        .unwrap(),
                    current_controls(&request),
                )
                .unwrap();
            let session_provider = plan.graph_work_provider().as_ptr();
            let result = world
                .application
                .execute_application_query_one_shot(&phase, plan)
                .unwrap();
            assert_eq!(result.rows().len(), 1);
            (result.receipt().clone(), session_provider)
        })
        .expect("the fixture read owns its installed host call")
}

#[test]
fn repeated_reads_share_one_installed_participation_identity() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let (cold, cold_session_provider) = read_once(&world);
    let (warm, warm_session_provider) = read_once(&world);

    // The warm receipt names exactly what the cold one names.
    assert!(!cold.graph_authority_identity().is_empty());
    assert!(!cold.provider_identity().is_empty());
    assert_eq!(
        warm.graph_authority_identity(),
        cold.graph_authority_identity()
    );
    assert_eq!(warm.provider_identity(), cold.provider_identity());
    // Every read, its plan and its graph-work session hold the one installed
    // backing instead of a per-read copy.
    assert_eq!(
        warm.graph_authority_identity().as_ptr(),
        cold.graph_authority_identity().as_ptr()
    );
    assert_eq!(
        warm.provider_identity().as_ptr(),
        cold.provider_identity().as_ptr()
    );
    assert_eq!(cold.provider_identity().as_ptr(), cold_session_provider);
    assert_eq!(warm_session_provider, cold_session_provider);
}

#[path = "correction_disclosure/mod.rs"]
pub mod correction_disclosure;
#[path = "derived_view/mod.rs"]
pub mod derived_view;
#[path = "disclosure_noninterference/mod.rs"]
pub mod disclosure_noninterference;
#[path = "foreign_scope_and_missing_disclosure_governance_open_no_plan_aut/mod.rs"]
pub mod foreign_scope_and_missing_disclosure_governance_open_no_plan_aut;
#[path = "freshness_stops/mod.rs"]
pub mod freshness_stops;
#[path = "graph_work_capacity/mod.rs"]
pub mod graph_work_capacity;
#[path = "identity_convergence/mod.rs"]
pub mod identity_convergence;
#[path = "lifecycle/mod.rs"]
pub mod lifecycle;
#[path = "lifecycle_mutations/mod.rs"]
pub mod lifecycle_mutations;
#[path = "optional_result_presence/mod.rs"]
pub mod optional_result_presence;
#[path = "ordering_support/mod.rs"]
pub mod ordering_support;
#[path = "result_projection/mod.rs"]
pub mod result_projection;
#[path = "root_guard_basis/mod.rs"]
pub mod root_guard_basis;
#[path = "root_selection/mod.rs"]
pub mod root_selection;
#[path = "runtime_support/mod.rs"]
pub mod runtime_support;
#[path = "scope_liveness/mod.rs"]
pub mod scope_liveness;
#[path = "shared_basis/mod.rs"]
pub mod shared_basis;
