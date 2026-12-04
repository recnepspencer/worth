use worth_query_execution::facade::primary_graph::CommitPlan;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use crate::domain_computation::primary_graph::tests::application_attempt::optional_output_role::*;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_checkpoint::facts::payload::sequence::FactSequence;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_attempt::fact::WorthQueryApplicationObservedFact as Fact;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_checkpoint::facts::decode as decode_producer_facts;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_checkpoint::facts::encode as encode_producer_facts;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::output_reuse::selection::compare_retained_output_dependencies;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::output_reuse::selection::OutputDependencySelection;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::product_publication::publish_relational_mutation_on_application;
use worth_query_execution::facade::domain_computation::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_declaration::facade::application_schema::ApplicationScalarValueBinding;
use worth_query_declaration::facade::application_schema::StringApplicationValueBinding;
use worth_relational::facade::transactions::AspectFieldPatch;
use worth_relational::facade::transactions::EntityMutationIntent;
use worth_relational::facade::transactions::MutationIntent;
use worth_relational::facade::transactions::UpdateEntityFieldsIntent;
use worth_relational::facade::transactions::WorkerIntentBatch;

#[test]
fn handler_absence_selection_competes_at_the_real_commit_boundary() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let (loser, loser_key) = {
        execute_with_key(
            &world,
            OptionalOutputPlan::RequiredAfterIndexedAbsence,
            "loser",
        )
    };
    let Ok(HandlerResult::Completed(loser)) = loser else {
        panic!("the installed handler must retain the absent predicate");
    };
    let (loser, _) = loser.into_parts();
    let (winner, winner_key) = {
        execute_with_key(
            &world,
            OptionalOutputPlan::RequiredAfterIndexedAbsence,
            "winner",
        )
    };
    let Ok(HandlerResult::Completed(winner)) = winner else {
        panic!("both decisions see the same absence");
    };
    let (winner, _) = winner.into_parts();
    let winner_outcome = world.application.compare_and_commit(
        winner,
        CommitPlan::ordinary(winner_key),
        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
    );
    assert!(
        matches!(
            winner_outcome,
            WorthQueryApplicationCommitOutcome::Committed(_)
        ),
        "winner: {winner_outcome:?}"
    );
    let committed_head = world
        .application
        .with_host_advancement(|phase| {
            world
                .selected_product(&(phase).test_host_request_for_test())
                .product()
                .selected_commit()
                .clone()
        })
        .expect("the fixture metadata read owns its host call");
    let outcome = world.application.compare_and_commit(
        loser,
        CommitPlan::ordinary(loser_key),
        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
    );
    worth_query_testkit_execution_primary_graph_application_attempt::domain_computation::primary_graph::tests::application_attempt::decision_currentness::assert_changed_decision(outcome, "a competing indexed absence");
    world
        .application
        .with_host_advancement(|phase| {
            assert_eq!(
                world
                    .selected_product(&(phase).test_host_request_for_test(),)
                    .product()
                    .selected_commit(),
                &committed_head
            )
        })
        .expect("the fixture metadata read owns its host call");
    let _published = world
        .application
        .with_host_advancement(|phase| {
            resolved_account(
                &(phase).test_host_request_for_test(),
                &world,
                "pending-membership",
                &live_scope(),
            )
        })
        .expect("the fixture entity read owns its host call");
}

/// Unit codec & rebase check for `Fact::IndexedEntitySelection`. Real cold-index
/// Directory Home close/reopen verification lives in
/// `worth-query-court-decl-host-integration::host::application_home::reopening::indexed_selection_reopen`.
#[test]
fn handler_predicate_rebases_and_fact_codec_roundtrips_against_index_membership() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let (execution, key) = { execute(&world, OptionalOutputPlan::RequiredAfterIndexedAbsence) };
    let Ok(HandlerResult::Completed(completed)) = execution else {
        panic!("the installed handler completes its indexed decision");
    };
    let (program, _) = completed.into_parts();
    let outcome = world.application.compare_and_commit(
        program,
        CommitPlan::ordinary(key),
        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
    );
    let WorthQueryApplicationCommitOutcome::Committed(receipt) = outcome else {
        panic!("the indexed handler publishes through the production commit lane: {outcome:?}");
    };
    let facts = (*(*world.application.runtime_for_test()).primary_provider_for_test())
        .graph_for_test()
        .output_lineage
        .lock()
        .unwrap()
        .checkpoint_facts_for_receipt_for_test(&receipt)
        .map(|(facts, _)| facts)
        .unwrap();
    let subject = receipt
        .output_correspondence()
        .outputs_of_for_test::<OptionalOutputs>()
        .unwrap()
        .entity::<OptionalSubject>()
        .unwrap()
        .entity_id();
    assert!(facts.iter().any(|fact| matches!(fact,
        Fact::IndexedEntitySelection { value, candidates, .. }
        if value == &StringApplicationValueBinding::encode(&"pending-membership".to_owned()).unwrap()
            && candidates == &[subject]
    )), "the precommit absence must rebase to the member this candidate publishes: {facts:?}");
    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            assert!(matches!(
                selection(
                    &host_custody.borrowed_request_for_test(),
                    &world.application,
                    &facts
                ),
                OutputDependencySelection::Reuse
            ))
        })
        .expect("the fixture read owns its installed host call");

    let durable = encode_producer_facts(&facts).expect("all rebased handler reads are durable");
    let restored = decode_producer_facts(
        &durable,
        None,
        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
    )
    .unwrap();
    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            assert!(matches!(
                selection(
                    &host_custody.borrowed_request_for_test(),
                    &world.application,
                    &restored
                ),
                OutputDependencySelection::Reuse
            ))
        })
        .expect("the fixture read owns its installed host call");
    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            change_status(
                &host_custody.borrowed_request_for_test(),
                &world.application,
                subject,
                "left-membership",
            )
        })
        .expect("the fixture read owns its installed host call");
    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            assert!(matches!(
                selection(
                    &host_custody.borrowed_request_for_test(),
                    &world.application,
                    &restored
                ),
                OutputDependencySelection::FreshRequired
            ))
        })
        .expect("the fixture read owns its installed host call");
}

pub fn selection(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    application: &WorthQueryPrimaryGraphApplicationRuntime<IdentityExecutionSchema>,
    facts: &(impl FactSequence + ?Sized),
) -> OutputDependencySelection {
    let selected = application
        .select_product_branch_for_test(
            execution,
            application.product_runtime().default_branch_for_test(),
        )
        .unwrap();
    (*(*(*application.runtime_for_test()).primary_provider_for_test()).graph_for_test())
        .with_runtime(execution, |runtime| {
            compare_retained_output_dependencies(
                execution,
                runtime,
                selected.application_basis_for_test().snapshot_handle(),
                true,
                Some(facts),
            )
            .unwrap()
        })
}

pub fn change_status(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    application: &WorthQueryPrimaryGraphApplicationRuntime<IdentityExecutionSchema>,
    subject: worth_relational::facade::identity::EntityId,
    value: &str,
) {
    let field = select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus");
    let locator = (*(*application.runtime_for_test())
        .primary_graph_for_test()
        .unwrap()
        .layout_for_test())
    .field_locator_for_test(field.entity(), field.aspect(), field.field())
    .unwrap()
    .clone();
    publish_relational_mutation_on_application(
        execution,
        application,
        WorkerIntentBatch::new("restored-indexed-selection").push(MutationIntent::Entity(
            EntityMutationIntent::UpdateFields(UpdateEntityFieldsIntent {
                entity_id: subject,
                fields: AspectFieldPatch::from(std::collections::BTreeMap::from([(
                    locator,
                    StringApplicationValueBinding::encode(&value.to_owned()).unwrap(),
                )]))
                .into(),
            }),
        )),
    );
}
