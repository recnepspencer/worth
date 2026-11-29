use std::sync::Arc;
use std::time::Duration;

use worth_query_admission::facade::authenticated_principal::WorthQueryCancellationSource;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;

use crate::domain_computation::primary_graph::tests::inbound_admission::fixture::installed_world;
use crate::domain_computation::primary_graph::tests::inbound_admission::schema::WideNotifyOperation;
use crate::domain_computation::primary_graph::tests::inbound_admission::tests::helpers::completion_records;
use crate::domain_computation::primary_graph::tests::inbound_admission::verifier::signed_envelope;
use crate::domain_computation::primary_graph::tests::inbound_admission::verifier::signed_envelope_for_seconds;
use crate::domain_computation::primary_graph::tests::inbound_admission::verifier::TestVerifier;
use worth_query_execution::court_doors_for_test::domain_computation::application_aftermath::external_effect::inbound::custody::WorthQueryInboundPublicationClaim;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_runtime::inbound_occurrence::receive::WorthQueryInboundAdmission;
use worth_query_execution::facade::domain_computation::WorthQueryInboundPendingReason as Reason;
use worth_query_execution::facade::domain_computation::WorthQueryInboundReceiptPosture as Posture;

#[test]
fn verified_second_callback_is_accepted_while_publication_slot_is_busy() {
    let world = installed_world();
    let operation = world
        .application
        .installed_schema()
        .installed_operation(WideNotifyOperation::reference())
        .unwrap();
    let handle = world
        .application
        .install_inbound_occurrence_verifier(&operation, Arc::new(TestVerifier))
        .unwrap();
    let first = { world.commit_wide_dispatch(151, "first-held-publication") };
    let first_record = first.dispatch_outbox().unwrap();
    let first_envelope = signed_envelope(first_record, [0xd1; 32], first_record.payload(), false);
    let WorthQueryInboundAdmission::New(first_accepted, true) = world
        .application
        .admit_inbound_occurrence_for_test(&handle, &first_envelope)
        .unwrap()
    else {
        panic!("first authenticated owner must reserve the publication slot");
    };
    let second = { world.commit_wide_dispatch(152, "second-queued-publication") };
    let second_record = second.dispatch_outbox().unwrap();
    let second_envelope =
        signed_envelope(second_record, [0xd2; 32], second_record.payload(), false);
    let request = worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope();
    let receipt = world
        .application
        .receive_inbound_occurrence(&handle, &second_envelope, &request)
        .unwrap();
    assert_eq!(receipt.posture(), Posture::AcceptedPending);
    assert_eq!(
        receipt.pending_reason(),
        Some(Reason::PublicationAtCapacity)
    );
    assert!(receipt.requires_maintenance_cue());
    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            assert_eq!(
                completion_records(&host_custody.borrowed_request_for_test(), &world),
                0
            )
        })
        .expect("the fixture read owns its installed host call");
    assert_eq!(
        world
            .application
            .observe_inbound_cost(&handle)
            .unwrap()
            .accepted_occurrences(),
        2
    );
    world
        .application
        .with_host_advancement(|active_phase| {
            let phase = &active_phase;

            assert_eq!(
                world
                    .application
                    .progress_accepted_inbound_occurrence_for_test(
                        &phase.borrowed_request_for_test(),
                        phase,
                        first_accepted,
                        &request
                    )
                    .unwrap(),
                Posture::Performed
            );
        })
        .expect("fixture owner admits its advancement");

    world
        .application
        .with_host_advancement(|active_phase| {
            let phase = &active_phase;
            assert_eq!(
                world
                    .application
                    .progress_retained_inbound_occurrence_for_test(
                        &phase.borrowed_request_for_test(),
                        phase,
                        *second_record.correlation().bytes(),
                        &request
                    )
                    .unwrap(),
                Posture::Performed
            );
        })
        .expect("fixture owner admits its advancement");

    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            assert_eq!(
                completion_records(&host_custody.borrowed_request_for_test(), &world),
                2
            )
        })
        .expect("the fixture read owns its installed host call");
}

#[test]
fn signed_validity_span_exceeding_installed_window_is_not_called_expired() {
    let world = installed_world();
    let dispatched = { world.commit_dispatch(153, "excess-validity-span") };
    let record = dispatched.dispatch_outbox().unwrap();
    let envelope = signed_envelope_for_seconds(record, [0xd3; 32], record.payload(), false, 61);
    let request = worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope();
    assert!(matches!(
        world.application.receive_inbound_occurrence(&world.verifier, &envelope, &request),
        Err(worth_query_execution::facade::domain_computation::WorthQueryInboundAdmissionDenial::ValidityWindowExceeded)
    ));
    assert_eq!(
        world
            .application
            .observe_inbound_cost(&world.verifier)
            .unwrap()
            .accepted_occurrences(),
        0
    );
}

#[test]
fn retained_public_correlation_cannot_accept_after_signed_cutoff() {
    let world = installed_world();
    let dispatched = { world.commit_dispatch(155, "phase-cutoff") };
    let record = dispatched.dispatch_outbox().unwrap();
    let envelope = signed_envelope_for_seconds(record, [0xd5; 32], record.payload(), false, 1);
    let correlated = world
        .application
        .authenticate_inbound_occurrence(&world.verifier, &envelope)
        .unwrap()
        .correlate()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_secs(2));
    assert!(matches!(
        correlated.accept(),
        Err(worth_query_execution::facade::domain_computation::WorthQueryInboundAdmissionDenial::Expired)
    ));
    assert_eq!(
        world
            .application
            .observe_inbound_cost(&world.verifier)
            .unwrap()
            .accepted_occurrences(),
        0
    );
}

#[test]
fn dropping_admitted_public_phase_releases_publication_slot_but_keeps_custody() {
    let world = installed_world();
    let operation = world
        .application
        .installed_schema()
        .installed_operation(WideNotifyOperation::reference())
        .unwrap();
    let handle = world
        .application
        .install_inbound_occurrence_verifier(&operation, Arc::new(TestVerifier))
        .unwrap();
    let first = { world.commit_wide_dispatch(156, "abandoned-public-phase") };
    let record = first.dispatch_outbox().unwrap();
    let envelope = signed_envelope(record, [0xd6; 32], record.payload(), false);
    let admitted = world
        .application
        .authenticate_inbound_occurrence(&handle, &envelope)
        .unwrap()
        .correlate()
        .unwrap()
        .accept()
        .unwrap();
    drop(admitted);
    assert_eq!(
        world
            .application
            .observe_inbound_cost(&handle)
            .unwrap()
            .accepted_occurrences(),
        1
    );
    let second = { world.commit_wide_dispatch(157, "next-publication") };
    let second_record = second.dispatch_outbox().unwrap();
    let second_envelope =
        signed_envelope(second_record, [0xd7; 32], second_record.payload(), false);
    let request = worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope();
    assert_eq!(
        world
            .application
            .receive_inbound_occurrence(&handle, &second_envelope, &request)
            .unwrap()
            .posture(),
        Posture::Performed
    );
    world
        .application
        .with_host_advancement(|active_phase| {
            let phase = &active_phase;
            assert_eq!(
                world
                    .application
                    .progress_retained_inbound_occurrence_for_test(
                        &phase.borrowed_request_for_test(),
                        phase,
                        *record.correlation().bytes(),
                        &request
                    )
                    .unwrap(),
                Posture::Performed
            );
        })
        .expect("fixture owner admits its advancement");
}

#[test]
fn old_executed_phase_drop_cannot_release_a_new_publication_claim() {
    let world = installed_world();
    let dispatched = { world.commit_dispatch(158, "reclaimed-publication-claim") };
    let record = dispatched.dispatch_outbox().unwrap();
    let envelope = signed_envelope(record, [0xd8; 32], record.payload(), false);
    let mut old_phase = world
        .application
        .authenticate_inbound_occurrence(&world.verifier, &envelope)
        .unwrap()
        .correlate()
        .unwrap()
        .accept()
        .unwrap();

    let cancellation = WorthQueryCancellationSource::new();
    cancellation.cancel();
    let cancelled = WorthQueryRequestScope::new(
        Some(worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system().now() + Duration::from_secs(60)),
        cancellation.token(),
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let receipt = old_phase.progress_for_test(&cancelled).unwrap();
    assert_eq!(receipt.posture(), Posture::AcceptedPending);
    assert_eq!(receipt.pending_reason(), Some(worth_query_execution::facade::domain_computation::WorthQueryInboundPendingReason::ExecutionRequest(worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial::Interrupted(worth_query_execution::facade::application_contribution::WorthQueryManagedComputationInterruption::Cancelled))));

    let reclaimed = world
        .application
        .admit_inbound_occurrence_for_test(&world.verifier, &envelope)
        .unwrap();
    let WorthQueryInboundAdmission::Duplicate(accepted, WorthQueryInboundPublicationClaim::Claimed) =
        reclaimed
    else {
        panic!("retryable custody must grant the later publication claim");
    };
    drop(old_phase);
    assert!(matches!(
        world
            .application
            .admit_inbound_occurrence_for_test(&world.verifier, &envelope)
            .unwrap(),
        WorthQueryInboundAdmission::Duplicate(_, WorthQueryInboundPublicationClaim::Publishing)
    ));
    world
        .application
        .with_host_advancement(|active_phase| {
            let phase = &active_phase;
            assert_eq!(
                world
                    .application
                    .progress_accepted_inbound_occurrence_for_test(
                        &phase.borrowed_request_for_test(),
                        phase,
                        accepted,
                        &worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope()
                    )
                    .unwrap(),
                Posture::Performed
            );
        })
        .expect("fixture owner admits its advancement");
}

#[test]
fn completion_execution_unwind_releases_the_publication_claim_for_retry() {
    let world = installed_world();
    let dispatched = world.commit_dispatch(155, "completion-unwind");
    let record = dispatched.dispatch_outbox().unwrap();
    let envelope = signed_envelope(record, [0xd5; 32], record.payload(), false);
    let request = worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope();
    let provider = world
        .application
        .runtime_for_test()
        .primary_provider_for_test()
        .clone();
    let maximum = std::num::NonZeroUsize::MIN;
    assert!(provider.inbound_reconstruction_page(maximum).is_ok());
    let fired = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let fire = Arc::clone(&fired);
    let inspection = Arc::clone(&provider);
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        worth_execution::with_request_consult_observer_for_test(
            move |_| {
                if inspection.inbound_reconstruction_page(maximum).is_err()
                    && !fire.swap(true, std::sync::atomic::Ordering::Relaxed)
                {
                    panic!("unwind inside execution after the completion claim");
                }
            },
            || {
                world
                    .application
                    .receive_inbound_occurrence(&world.verifier, &envelope, &request)
            },
        )
    }));
    assert!(fired.load(std::sync::atomic::Ordering::Relaxed));
    assert!(provider.inbound_reconstruction_page(maximum).is_ok());
    let receipt = world
        .application
        .receive_inbound_occurrence(&world.verifier, &envelope, &request)
        .unwrap();
    assert_eq!(receipt.posture(), Posture::Performed);
    world
        .application
        .with_host_advancement(|phase| {
            let host = phase.test_host_request_for_test();
            assert_eq!(
                completion_records(&host.borrowed_request_for_test(), &world),
                1
            );
        })
        .unwrap();
}
