//! A performed producer retains selection facts through commit rebase.
use super::*;
use worth_execution::ExecutionAllocationPolicy::SystemAllocation;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::{
    application_attempt::effect_program::output_correspondence::role_use::OutputRoleUse,
    output_lineage::invalidation::fact_key::FactPostingKey,
};
use worth_query_execution::facade::primary_graph::CommitPlan;
use worth_query_execution::facade::domain_computation::{
    WorthQueryApplicationCommitOutcome, WorthQueryApplicationCommitReceipt, WorthQueryApplicationIdempotencyBinding,
};
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::{
    application_attempt::preimage_evidence::{RetainedAccount, RetentionOutputs},
    fixture::own_write_computation::OwnWriteComputation,
};

#[test]
fn a_committed_producer_posts_its_empty_selection_dependency() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    install_family(&world);
    world.declare_output_contract::<RetentionOutputs>("RetentionOutputs");
    let receipt = commit_consumer(&world, 0);
    let consumer = Arc::clone(receipt.exact_output_settlement_for_test().unwrap());
    world
        .application
        .with_host_advancement(|phase| {
            let host = phase.test_host_request_for_test();
            let execution = &host.borrowed_request_for_test();
            let graph = world
                .application
                .runtime_for_test()
                .primary_graph_for_test()
                .unwrap();
            let handle = graph.integration_handle_for_test();
            let owner = handle.source_owner_for_test().invalidation_owner_for_test();
            let selected = world.selected_product(&host);
            let account = |status: &str| {
                selected
                    .resolve_entity(
                        &phase,
                        select_field::<_, _, _, String, _, _>(
                            ExecutionRecords,
                            Account,
                            AccountPolicy,
                            "AccountStatus",
                        ),
                        status.to_owned(),
                        &live_scope(),
                        WorthQueryPrincipalResolutionMode::Ordinary,
                    )
                    .unwrap()
                    .entity_id_for_test()
            };
            let scope = account("open");
            let upstream = account("unrelated");
            let (_, product, _) = world.selected_product(&host).into_parts_for_test();
            handle.with_runtime(execution, |runtime| {
                let snapshot = selected.application_basis_for_test().snapshot_handle();
                let head = runtime.read_truth().positioned_snapshot(snapshot).unwrap();
                assert!(matches!(
                    currentness(owner, &head, &consumer),
                    SourceSettlementCurrentness::Clean
                ));
                let member = record_member(
                    &world,
                    execution,
                    runtime,
                    snapshot,
                    product.observation_for_test(),
                    scope,
                    upstream,
                    7,
                    Arc::from([WorthQueryApplicationObservedFact::SourceEntity {
                        entity_id: scope,
                    }]),
                );
                let cell = owner.cell_for_read_for_test(&head).unwrap().unwrap();
                let image = cell.read_image();
                let key =
                    FactPostingKey::CurrentOutputSource(member.identity.source_for_test().clone());
                assert!(image
                    .payload()
                    .current_for_test()
                    .postings_for_test()
                    .contains_key(&key));
                let leaf = RecordedSettlementIdentity::retain_for_test(
                    consumer.source_for_test(),
                    consumer.coordinate_for_test(),
                    9,
                );
                register(
                    owner,
                    Arc::clone(&leaf),
                    Arc::from([]),
                    &head,
                    OrdSet::unit(Arc::clone(&consumer)),
                );
                assert!(owner
                    .post_readmitted_chain(runtime, snapshot, &head, &[member])
                    .unwrap());
                assert!(matches!(
                    currentness(owner, &head, &consumer),
                    SourceSettlementCurrentness::Dirty(_)
                ));
                assert!(matches!(
                    currentness(owner, &head, &leaf),
                    SourceSettlementCurrentness::PendingUpstream(_)
                ));
            });
        })
        .unwrap();
    commit_consumer(&world, 1);
}

fn commit_consumer(
    world: &AuthorizationWorld,
    expected: usize,
) -> WorthQueryApplicationCommitReceipt {
    let (program, key, dependency) = world.application.with_host_advancement(|phase| {
        let host = phase.test_host_request_for_test();
        let execution = &host.borrowed_request_for_test();
        let request = live_scope();
        let external = world.authenticate("alice", Duration::from_secs(60), &request);
        let selected = world.selected_product(&host);
        let principal = selected.resolve_authenticated_principal(&phase, &world.binding, &external, &request, WorthQueryPrincipalResolutionMode::Ordinary).unwrap();
        let account = selected.resolve_entity(&phase,
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountStatus"),
            "open".to_owned(), &request, WorthQueryPrincipalResolutionMode::Ordinary,
        ).unwrap();
        let operation = world.application.installed_schema().installed_operation(OwnWriteComputation::reference()).unwrap();
        let mut admission = selected.authorize_operation(&phase, &principal, &account, &operation, Default::default(), &request).unwrap();
        admission.bind_source_partition_for_test([7; 32]);
        let label = select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountLabel");
        let (answer, projection, _) = world.invariant.project_admitted_operation(&phase, &admission, |reader, scope| {
            reader.require_decision_field(scope, label.clone()).unwrap();
            match reader.current_output::<Family, Account>(scope).unwrap() {
                WorthQueryCurrentOutputSelection::Missing => 0,
                WorthQueryCurrentOutputSelection::Unique(_) => 1,
                _ => panic!("fixture has at most one output"),
            }
        }, SystemAllocation).unwrap().into_parts();
        assert_eq!(answer, expected);
        let reads = world.application.begin_projected_application_read_attempt(&phase, admission, projection, SystemAllocation).unwrap();
        let mut effects = reads.complete_projected_dependencies(&phase, SystemAllocation).unwrap().begin_effect_program();
        let target = effects.existing_entity(&account).unwrap();
        effects.prepare_output_contract_for_test::<RetentionOutputs>();
        effects.bind_output_for_test(OutputRoleUse::fixed_for_test::<RetainedAccount>(), &target).unwrap();
        effects.write_field(&target, label, answer.to_string()).unwrap();
        let mut program = effects.finish().unwrap();
        let (key, dependency) = program.producer_idempotency_identities::<RetentionOutputs>(
            &world.application, execution, [11; 32],
            worth_relational::facade::mvcc::RequiredOutputProducingImplementation::from_checkpoint([0x11;16], [0x22;32]).unwrap(),
            None, SystemAllocation, false,
        ).unwrap();
        (program, key, dependency)
    }).unwrap();
    let idempotency = WorthQueryApplicationIdempotencyBinding::new_for_test(
        key,
        [u8::try_from(expected).unwrap(); 32],
    )
    .bind_source(Some(&[11; 32]))
    .bind_source_partition(&[7; 32])
    .bind_producer_dependency(&dependency);
    let WorthQueryApplicationCommitOutcome::Committed(receipt) =
        world.application.compare_and_commit(
            program,
            CommitPlan::ordinary(idempotency).retain_output_observation(),
            SystemAllocation,
        )
    else {
        panic!("the producer must commit")
    };
    receipt
}
