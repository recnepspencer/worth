//! The domain edit and canonical completion share the same performed World original.
use super::*;
use dispatch::{
    inbound_action::AtomicNoticeIntent, inbound_source::AtomicNotice, notify::NotifyAccountBalance,
};
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationInboundOccurrencesExt,
    primary_graph::WorthQueryInboundVerifierInstallationDenial, runtime::ExecutionAllocationPolicy,
};

#[test]
fn atomic_inbound_domain_edit_and_marker_land_together_before_duplicates_are_completed() {
    let owners = Owners::new();
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let (home, rail) = owners.open(execution, true, &[Outcome::Acknowledged]);
    let (_, scope) = pending_support::scope();
    let application = home.runtime().runtime();
    let outbox = application
        .installed_schema()
        .installed_operation(AtomicNotice::reference())
        .unwrap();
    let principal =
        identity::inspection_authentication::authenticate(application.installed_schema(), &scope);
    let verifier = Arc::new(PinnedVerifier::new("atomic-callback-audience"));
    assert!(matches!(
        application.install_inbound_occurrence_verifier(&outbox, verifier.clone()),
        Err(WorthQueryInboundVerifierInstallationDenial::CompletionOperationMismatch)
    ));
    let service = principal.clone();
    let key = 42;
    let handle = application
        .inbound_occurrences()
        .install_with_completion(&outbox, verifier.clone(), move |claims| {
            let balance = u64::from_be_bytes(claims.payload.as_slice().try_into().ok()?);
            Some((service.clone(), NotifyAccountBalance { balance }, key))
        })
        .unwrap();
    let route = Route { handle, verifier };
    let balance = 1234;
    let effect = emit_notice(&home, AtomicNoticeIntent(balance), balance, &scope);
    let body = route.message(&owners, &effect, 81);
    let later = route.message(&owners, &effect, 82);

    let pause = application
        .world_operation_control_for_test()
        .pause_before_product_compare_for_test(NonZeroUsize::new(1).unwrap());
    let receipt = std::thread::scope(|threads| {
        let worker = threads.spawn(|| {
            application
                .inbound_occurrences()
                .receive(&route.handle, &body, &scope)
                .execute()
        });
        let reached = pause.wait_until_reached(Duration::from_secs(20));
        let terminal_before = application.observe_inbound_terminal(&route.handle, effect.token);
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let handle = &route.handle;
        let body = &body;
        let scope = &scope;
        threads.spawn(move || {
            let receipt = application
                .inbound_occurrences()
                .receive(handle, body, scope)
                .execute();
            sender.send(receipt).unwrap();
        });
        let duplicate = receiver.recv_timeout(Duration::from_secs(10));
        pause.release();
        let receipt = worker.join().unwrap().unwrap();
        assert!(
            reached,
            "the actual combined proposal reached World compare"
        );
        assert!(
            terminal_before.is_none(),
            "Native alone does not settle inbound"
        );
        assert_eq!(
            duplicate
                .expect("duplicate returns while World compare is paused")
                .unwrap()
                .posture(),
            Posture::AlreadyAccepted,
        );
        receipt
    });
    assert_eq!(receipt.posture(), Posture::Performed);
    let (_, _, completion_attempt) = terminal(&home, &route, &effect);
    assert_eq!(
        receive(&home, &route, &later),
        Ok(Posture::AlreadyCompleted)
    );

    // Independently read the original mutation receipt with the same message
    // key. A separate marker commit would have a different World attempt.
    let replay = home
        .runtime()
        .request(&principal, &scope)
        .advanced()
        .mutate(NotifyAccountBalance { balance })
        .without_source()
        .idempotency(&key)
        .with_transport_idempotency(
            [81; 32],
            super::super::source_controls::signed_meaning(std::str::from_utf8(&body).unwrap()),
        )
        .execute_in_program(home.runtime(), ExecutionAllocationPolicy::SystemAllocation)
        .unwrap();
    let WorthQueryApplicationMutationOutcome::RecoveredCommitted(domain) = replay else {
        panic!("expected the original domain receipt: {replay:?}");
    };
    assert_eq!(domain.attempt_identity().ordinal(), completion_attempt);
    assert!(
        domain.changed_record_count()
            > domain.semantic_result().semantic().created_entities().len(),
        "the combined original changed the existing account"
    );
    assert_eq!(owners.handlers.load(Ordering::SeqCst), 2);
    assert_eq!(rail.contacts().len(), 1);
    close(home, &execution);
}
