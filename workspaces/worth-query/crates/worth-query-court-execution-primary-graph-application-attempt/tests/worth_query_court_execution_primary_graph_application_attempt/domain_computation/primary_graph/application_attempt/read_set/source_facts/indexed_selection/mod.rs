use worth_query_declaration::facade::application_schema::fragment::select_field;
pub use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_attempt::fact::movement::Movement;
pub use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_attempt::fact::WorthQueryApplicationObservedFact as Fact;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::application_attempt::authenticated_principal;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::application_attempt::resolved_account;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::world_installation::installed_authorization_world;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::product_publication::publish_relational_mutation;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountLabel;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountStatus;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::authorization_world_installation::AuthorizationWorld;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::TouchAccountOperation;
pub use worth_query_execution::facade::domain_computation::WorthQueryEntityResolutionDenial;
pub use worth_query_execution::facade::domain_computation::WorthQueryEntityResolutionDenialKind;
pub use worth_query_declaration::facade::application_schema::ApplicationScalarValueBinding;
pub use worth_query_declaration::facade::application_schema::StringApplicationValueBinding;
pub use worth_relational::facade::transactions::AspectFieldPatch;
pub use worth_relational::facade::transactions::EntityMutationIntent;
pub use worth_relational::facade::transactions::MutationIntent;
pub use worth_relational::facade::transactions::UpdateEntityFieldsIntent;
pub use worth_relational::facade::transactions::WorkerIntentBatch;

#[test]
fn distinct_absent_predicates_survive_sealing_and_compare_only_their_own_matches() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let request = live_scope();
    let actor = world
        .application
        .with_host_advancement(|phase| {
            authenticated_principal(&(phase).test_host_request_for_test(), &world, &request)
        })
        .expect("the fixture read owns its installed host call");
    let account = world
        .application
        .with_host_advancement(|phase| {
            resolved_account(
                &(phase).test_host_request_for_test(),
                &world,
                "open",
                &request,
            )
        })
        .expect("the fixture read owns its installed host call");
    let operation = world
        .application
        .installed_schema()
        .installed_operation(TouchAccountOperation::reference())
        .unwrap();
    let admission = world
        .application
        .with_host_advancement(|phase| {
            world
                .selected_product(&(phase).test_host_request_for_test())
                .authorize_operation(
                    &phase,
                    &actor,
                    &account,
                    &operation,
                    Default::default(),
                    &request,
                )
                .unwrap()
        })
        .expect("the fixture read owns its installed host call");
    let (_, projection, work) = world
        .application
        .with_host_advancement(|phase| {
            world
                .invariant
                .project_admitted_operation(
                    &phase,
                    &admission,
                    |reader, _| {
                        for value in ["missing-a", "missing-b"] {
                            assert!(reader
                                .decision_select_entities(
                                    select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
                                    value.to_owned(),
                                    2,
                                )
                                .unwrap()
                                .is_empty());
                        }
                    },
                    worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                )
                .unwrap()
                .into_parts()
        })
        .expect("the fixture read owns its installed host call");
    assert_eq!(work.equality_lookups(), 2);
    assert_eq!(work.index_candidates_examined(), 0);
    let reads = world
        .application
        .with_host_advancement(|phase| {
            world
                .application
                .begin_projected_application_read_attempt(
                    &phase,
                    admission,
                    projection,
                    worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                )
                .unwrap()
                .complete_projected_dependencies(
                    &phase,
                    worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                )
                .unwrap()
        })
        .expect("the fixture read owns its installed host call");
    let predicates = (*reads.facts_for_test())
        .iter_for_test()
        .filter(|fact| matches!(fact, Fact::IndexedEntitySelection { .. }))
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(
        predicates.len(),
        2,
        "the same index must retain both predicates"
    );
    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            assert!(currentness(
                &phase,
                &host_custody.borrowed_request_for_test(),
                &world,
                &predicates[0]
            ))
        })
        .expect("the fixture read owns its installed host call");
    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            assert!(currentness(
                &phase,
                &host_custody.borrowed_request_for_test(),
                &world,
                &predicates[1]
            ))
        })
        .expect("the fixture read owns its installed host call");

    world
        .application
        .with_host_advancement(|phase| set_unrelated_status(&phase, &world, "missing-a"))
        .expect("the fixture read owns its installed host call");
    let results = world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            predicates
                .iter()
                .map(|fact| {
                    currentness(
                        &phase,
                        &host_custody.borrowed_request_for_test(),
                        &world,
                        fact,
                    )
                })
                .collect::<Vec<_>>()
        })
        .expect("the fixture read owns its installed host call");
    assert_eq!(
        results,
        vec![false, true],
        "one predicate changes while the other survives the same index generation update"
    );
}

pub fn currentness(
    phase_custody: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<'_>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    world: &AuthorizationWorld,
    fact: &Fact,
) -> bool {
    let selected = world.selected_product(&(phase_custody).test_host_request_for_test());
    (*(*(*world.application.runtime_for_test()).primary_provider_for_test()).graph_for_test())
        .with_runtime(execution, |runtime| {
            let movement = fact
                .source_currentness_in_for_test(
                    runtime,
                    execution,
                    selected.application_basis_for_test().snapshot_handle(),
                )
                .unwrap()
                .unwrap();
            movement.movement_for_test() == Movement::Unmoved
        })
}

pub fn set_unrelated_status(
    phase_custody: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<'_>,
    world: &AuthorizationWorld,
    status: &str,
) {
    let field = select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus");
    set_unrelated_value(
        phase_custody,
        world,
        status,
        (field.entity(), field.aspect(), field.field()),
    );
}

pub fn set_unrelated_value(
    phase_custody: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<'_>,
    world: &AuthorizationWorld,
    status: &str,
    field: (&str, &str, &str),
) {
    let account = resolved_account(
        &(phase_custody).test_host_request_for_test(),
        world,
        "unrelated",
        &live_scope(),
    );
    let installed = (*(*world.application.runtime_for_test())
        .primary_graph_for_test()
        .unwrap()
        .layout_for_test())
    .field_locator_for_test(field.0, field.1, field.2)
    .unwrap();
    let locator = worth_foundational::facade::AspectFieldLocator::new(
        worth_foundational::facade::LocatorAuthority::Authoritative,
        installed.aspect().aspect_key().clone(),
        installed.field_path().clone(),
    );
    let fields = AspectFieldPatch::from(std::collections::BTreeMap::from([(
        locator,
        StringApplicationValueBinding::encode(&status.to_owned()).unwrap(),
    )]));
    publish_relational_mutation(
        &phase_custody.borrowed_request_for_test(),
        world,
        WorkerIntentBatch::new("indexed-selection-currentness").push(MutationIntent::Entity(
            EntityMutationIntent::UpdateFields(UpdateEntityFieldsIntent {
                entity_id: account.entity_id_for_test(),
                fields: fields.into(),
            }),
        )),
    );
}

#[path = "selection_denies_invalid_work_and_overflow_budgets_without_retai/mod.rs"]
pub mod selection_denies_invalid_work_and_overflow_budgets_without_retai;
