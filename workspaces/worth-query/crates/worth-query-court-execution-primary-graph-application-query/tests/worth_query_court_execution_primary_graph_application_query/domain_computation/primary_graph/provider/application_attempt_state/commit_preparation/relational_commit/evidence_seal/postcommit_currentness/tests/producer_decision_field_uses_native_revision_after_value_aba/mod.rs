//! producer decision field uses native revision after value aba.

use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_checkpoint::facts::decode as decode_producer_facts;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_checkpoint::facts::encode as encode_producer_facts;
use crate::domain_computation::primary_graph::provider::application_attempt_state::commit_preparation::relational_commit::evidence_seal::postcommit_currentness::tests::*;

#[test]
fn producer_decision_field_uses_native_revision_after_value_aba() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let (entity, locator) = world
        .application
        .with_host_advancement(|phase| account_note(&phase, &world, "account-1"))
        .expect("the fixture read owns its installed host call");
    let field = WorthQueryApplicationObservedFact::Field {
        entity_id: entity,
        kind: (*(*world.application.runtime_for_test())
            .primary_graph_for_test()
            .unwrap()
            .layout_for_test())
        .entity_kind_for_test(select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountIdentity").entity())
        .unwrap(),
        locator: planned(&locator),
        value: StringApplicationValueBinding::encode(&"reviewed".to_owned()).unwrap(),
    };
    let facts = world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            rebase_at_current(
                &phase,
                &host_custody.borrowed_request_for_test(),
                &world,
                vec![field.clone()],
            )
        })
        .expect("the fixture read owns its installed host call");
    let durable = decode_producer_facts(
        &encode_producer_facts(&facts)
            .expect("the rebased non-query producer decision field is checkpoint-comparable"),
        None,
        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
    )
    .expect("the complete producer fact set round-trips");
    assert_eq!(
        durable.iter().cloned().collect::<Vec<_>>(),
        facts.iter().cloned().collect::<Vec<_>>()
    );
    assert!(matches!(
        facts[0],
        WorthQueryApplicationObservedFact::SourceFieldRevision {
            native_revision: Some(_),
            ..
        }
    ));
    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            assert!(current(
                &phase,
                &host_custody.borrowed_request_for_test(),
                &world,
                &facts[0]
            ))
        })
        .expect("the fixture read owns its installed host call");
    world
        .application
        .with_host_advancement(|phase| {
            assert!(matches!(
                output_selection(&phase, &phase.borrowed_request_for_test(), &world, &durable),
                OutputDependencySelection::Reuse
            ))
        })
        .expect("the fixture read owns its installed host call");
    world
        .application
        .with_host_advancement(|phase| {
            assert_eq!(
                currentness(&phase, &phase.borrowed_request_for_test(), &world, &field),
                Err(WorthQuerySourceCurrentnessFailure::Unavailable),
                "a value-only fact cannot authorize output reuse"
            )
        })
        .expect("the fixture read owns its installed host call");

    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            set_note(
                &host_custody.borrowed_request_for_test(),
                &world,
                entity,
                locator.clone(),
                "temporary",
            )
        })
        .expect("the fixture read owns its installed host call");
    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            set_note(
                &host_custody.borrowed_request_for_test(),
                &world,
                entity,
                locator,
                "reviewed",
            )
        })
        .expect("the fixture read owns its installed host call");
    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            assert!(!current(
                &phase,
                &host_custody.borrowed_request_for_test(),
                &world,
                &facts[0]
            ))
        })
        .expect("the fixture read owns its installed host call");
    world
        .application
        .with_host_advancement(|phase| {
            assert!(matches!(
                output_selection(&phase, &phase.borrowed_request_for_test(), &world, &durable),
                OutputDependencySelection::FreshRequired
            ))
        })
        .expect("the fixture read owns its installed host call");
}
