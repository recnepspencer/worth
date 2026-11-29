//! A pending upstream cannot hide a conclusive change to a candidate's own output.
use worth_query_declaration::facade::application_schema::fragment::select_field;
use crate::domain_computation::primary_graph::output_lineage::invalidation::native_journey_tests::*;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::output_binding_identity::OutputBindingIdentity;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_attempt::effect_program::output_correspondence::WorthQueryCheckpointOutputRole;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::invariant_projection::consumed_output::ConsumedOutputEvidence;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::invariant_projection::consumed_output::verification::ConsumedOutputVerification;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::invariant_projection::consumed_output::verification::ConsumedOutputVerificationStop;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::output_lineage::native_output_witness::SealedNativeOutputWitness;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_attempt::effect_program::output_correspondence::WorthQueryApplicationOutputCorrespondence;
use worth_query_declaration::facade::application_operation::ApplicationMutationOutputPosture as WorthQueryApplicationOutputPosture;

#[test]
fn pending_candidate_rejects_changed_own_evidence_without_certifying_upstream() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let selected = world
        .application
        .with_host_advancement(|phase| {
            world.selected_product(&(phase).test_host_request_for_test())
        })
        .expect("the fixture read owns its installed host call");
    let entity = world
        .application
        .with_host_advancement(|phase| {
            selected
                .resolve_entity(
                    &phase,
                    select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
                    "open".to_owned(),
                    &live_scope(),
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap()
                .entity_id_for_test()
        })
        .expect("the fixture read owns its installed host call");
    let (_, product, _) = selected.into_parts_for_test();
    let coordinate = ProductCoordinate::new_for_test(
        product.observation_for_test().lifecycle_incarnation(),
        product.observation_for_test().reference_generation().get(),
    );
    let graph = (*world.application.runtime_for_test())
        .primary_graph_for_test()
        .unwrap();
    let layout = graph.layout_for_test();
    let handle = graph.integration_handle_for_test();
    let owner = (*handle.source_owner_for_test()).invalidation_owner_for_test();
    let status_ref = select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus");
    let label_ref = select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountLabel");
    let status = layout
        .field_locator_for_test(status_ref.entity(), status_ref.aspect(), status_ref.field())
        .unwrap()
        .clone();
    let label = layout
        .field_locator_for_test(label_ref.entity(), label_ref.aspect(), label_ref.field())
        .unwrap()
        .clone();
    let source = |output_binding| {
        SemanticSource::new_for_test((*world.application.runtime_for_test()).authority_identity_for_test().as_u64(), (*world.application.installed_schema_for_test()).binding_identity().clone(), worth_query_execution::facade::domain_computation::WorthQueryOperationScopeEntityBinding::from_entity_for_test(entity), output_binding)
    };
    let a = RecordedSettlementIdentity::retain_for_test(
        &source(OutputBindingIdentity::declared_for_test("StatusOutput")),
        coordinate,
        0,
    );
    let b = RecordedSettlementIdentity::retain_for_test(
        &source(OutputBindingIdentity::declared_for_test("DownstreamOutput")),
        coordinate,
        0,
    );
    let correspondence = WorthQueryApplicationOutputCorrespondence::from_checkpoint_roles_for_test(
        TypeId::of_for_test::<()>(),
        TypeId::of_for_test::<()>(),
        std::iter::empty(),
        &[WorthQueryCheckpointOutputRole::new_for_test(
            "account".into(),
            WorthQueryApplicationOutputPosture::Preserve,
            "Account".into(),
            entity,
        )],
        |_| Some(TypeId::of_for_test::<()>()),
        &worth_execution::ExecutionRequest::serial(&worth_execution::SerialRequest::from_memory(
            worth_execution::SerialMemoryBudget::new(None),
            worth_execution::CancellationToken::new(),
            None,
        )),
    )
    .unwrap();
    world.application.with_host_advancement(|phase| { let host_custody = phase.test_host_request_for_test(); let execution = &host_custody.borrowed_request_for_test(); handle.with_runtime_for_test(&host_custody.borrowed_request_for_test(), |runtime| {
        write_field(&host_custody.borrowed_request_for_test(), runtime, entity, label.clone(), "prime");
        let (before_handle, before) = snapshot(runtime);
        let a_facts: Arc<[_]> =
            Arc::from([field_fact(&host_custody.borrowed_request_for_test(), runtime, &before_handle, entity, status.clone())]);
        let own_fact = field_fact(&host_custody.borrowed_request_for_test(), runtime, &before_handle, entity, label.clone());
        register(
            owner,
            Arc::clone(&a),
            Arc::clone(&a_facts),
            &before,
            OrdSet::new(),
        );
        register(
            owner,
            Arc::clone(&b),
            Arc::from([own_fact.clone()]),
            &before,
            OrdSet::unit(Arc::clone(&a)),
        );
        let a_evidence = ConsumedOutputEvidence::retained_for_test(Arc::clone(&a), a_facts, vec![], None, Arc::new(before.clone()));
        let b_evidence = ConsumedOutputEvidence::retained_for_test(Arc::clone(&b), Arc::from([own_fact]), vec![a_evidence], None, Arc::new(before.clone()));
        // The original native output expectations are sealed from authentic
        // installed aspects, never from the later output head.
        let truth = runtime.read_truth();
        let mut output_facts = vec![WorthQueryApplicationObservedFact::Entity {
            entity_id: entity,
            kind: truth
                 .read_exact_snapshot_live_entity_kind(execution, &before_handle, entity).unwrap()
                .unwrap(),
        }];
        for aspect in layout.native_output_aspects_for_test("Account") {
            output_facts.push(WorthQueryApplicationObservedFact::SourceAspectRevision {
                entity_id: entity,
                aspect: aspect.clone(),
                native_revision: truth
                     .read_exact_snapshot_entity_aspect_version(execution, &before_handle, entity, aspect).unwrap()
                    .unwrap(),
            });
        }
let witness = SealedNativeOutputWitness::from_checkpoint_facts_for_test(&correspondence, layout, &output_facts)
        .unwrap()
        .unwrap();


        write_field(&host_custody.borrowed_request_for_test(), runtime, entity, status, "closed");
        let (pending_handle, pending) = snapshot(runtime);
        assert!(matches!(
            owner
                .currentness_for_test(&pending, &b)
                .unwrap(),
            SourceSettlementCurrentness::PendingUpstream(_)
        ));

        assert_eq!(
            ConsumedOutputEvidence::verify_many_with_admission_for_test(&host_custody.borrowed_request_for_test(),
                std::slice::from_ref(&b_evidence),
                owner,
                runtime,
                &pending_handle,
                &pending),
            Err(ConsumedOutputVerificationStop::PendingUpstream),
            "unchanged own facts cannot certify pending upstream"
        );

        assert_eq!(
            ConsumedOutputEvidence::verify_at_observation_for_test(&host_custody.borrowed_request_for_test(),
                &b,
                &worth_query_execution::court_doors_for_test::domain_computation::primary_graph::output_lineage::source_facts::RetainedSourceFacts::for_test_for_test(false, Arc::from([])).for_comparison().unwrap(),
                &[],
                None,
                &witness,
                owner,
                runtime,
                &pending_handle,
                &pending),
            Ok(ConsumedOutputVerification::ChangedUpstream),
            "the original output witness conclusively rejects the changed output"
        );
        write_field(&host_custody.borrowed_request_for_test(), runtime, entity, label, "changed-own-field");
        let (changed_handle, changed) = snapshot(runtime);

        assert_eq!(
            ConsumedOutputEvidence::verify_many_with_admission_for_test(&host_custody.borrowed_request_for_test(),
                std::slice::from_ref(&b_evidence),
                owner,
                runtime,
                &changed_handle,
                &changed),
            Ok(ConsumedOutputVerification::ChangedDirectFact(0))
        );
        for snapshot in [before_handle, pending_handle, changed_handle] {
            runtime.snapshots().release_snapshot(&snapshot).unwrap();
        }
    }) }).expect("the fixture read owns its installed host call");
}
