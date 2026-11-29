//! Rejected message custody is independent of completion by correlation.
use super::*;

#[test]
fn denied_atomic_callback_replays_its_rejection_after_reopen_without_running_the_handler() {
    assert_atomic_callback_rejection(|_| Some(u64::MAX), 2);
}

#[test]
fn unmapped_atomic_callback_replays_its_rejection_after_reopen() {
    assert_atomic_callback_rejection(|_| None, 1);
}

fn assert_atomic_callback_rejection(balance: fn(&Claims) -> Option<u64>, handler_calls: usize) {
    let owners = Owners::new();
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let (home, rail) = owners.open(execution, true, &[Outcome::Acknowledged]);
    let (_, scope) = pending_support::scope();
    let verifier = Arc::new(PinnedVerifier::new("atomic-callback-audience"));
    let route = install_atomic_route(&home, verifier.clone(), 43, balance);
    let effect = emit_notice(&home, AtomicNoticeIntent(1234), 1234, &scope);
    let body = route.message(&owners, &effect, 83);
    let original_head = home.committed_basis_version();

    for _ in 0..2 {
        let receipt = home
            .inbound()
            .receive(&route.handle, &body, &scope)
            .execute()
            .unwrap();
        assert_eq!(receipt.posture(), Posture::Rejected);
        let refusal = receipt.rejection().expect("rejected signed occurrence");
        assert_eq!(
            refusal.kind(),
            worth_query_host::facade::primary_graph::WorthQueryInboundPermanentDenialKind::CallbackRejected
        );
        assert_eq!(refusal.message_identity(), &[83; 32]);
        assert!(home
            .inbound()
            .observe_terminal(&route.handle, effect.token)
            .is_none());
        assert!(!home.committed_basis_version().changed_since(original_head));
        assert_eq!(owners.handlers.load(Ordering::SeqCst), handler_calls);
    }
    assert_eq!(rail.contacts().len(), 1);
    close(home, &execution);

    let (reopened, rail) = owners.open(execution, false, &[]);
    let route = install_atomic_route(&reopened, verifier, 43, |_| {
        panic!("the durable rejection must bypass the callback");
    });
    assert_eq!(receive(&reopened, &route, &body), Ok(Posture::Rejected));
    assert_eq!(owners.handlers.load(Ordering::SeqCst), handler_calls);
    assert!(rail.contacts().is_empty());
    close(reopened, &execution);
}

#[test]
fn a_second_verified_message_completes_a_rejected_correlation_and_survives_reopen() {
    let owners = Owners::new();
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let (home, rail) = owners.open(execution, true, &[Outcome::Acknowledged]);
    let (_, scope) = pending_support::scope();
    let verifier = Arc::new(PinnedVerifier::new("atomic-callback-audience"));
    let route = install_atomic_route(&home, verifier.clone(), 44, |claims| {
        (claims.message_identity != [85; 32])
            .then(|| signed_balance(claims))
            .flatten()
    });
    let effect = emit_notice(&home, AtomicNoticeIntent(1234), 1234, &scope);
    let rejected = route.message(&owners, &effect, 85);
    let completed = route.message(&owners, &effect, 86);
    assert_eq!(receive(&home, &route, &rejected), Ok(Posture::Rejected));
    assert!(home
        .inbound()
        .observe_terminal(&route.handle, effect.token)
        .is_none());
    assert_eq!(receive(&home, &route, &completed), Ok(Posture::Performed));
    let original = terminal(&home, &route, &effect);
    assert_eq!(owners.handlers.load(Ordering::SeqCst), 2);
    assert_eq!(
        rail.contacts()
            .iter()
            .filter(|contact| contact.effect == effect.token)
            .count(),
        1,
        "the original dispatch contacts its rail exactly once",
    );
    close(home, &execution);

    let (reopened, rail) = owners.open(execution, false, &[]);
    let route = install_atomic_route(&reopened, verifier, 44, |_| {
        panic!("the durable message dispositions must resolve before the callback");
    });
    assert_eq!(terminal(&reopened, &route, &effect), original);
    assert_eq!(receive(&reopened, &route, &rejected), Ok(Posture::Rejected));
    assert_eq!(
        receive(&reopened, &route, &completed),
        Ok(Posture::AlreadyCompleted)
    );
    assert_eq!(owners.handlers.load(Ordering::SeqCst), 2);
    assert!(rail.contacts().is_empty());
    close(reopened, &execution);
}

#[test]
fn a_memory_home_retains_its_rejected_message_without_a_terminal() {
    let owners = Owners::new();
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let request = dispatch::request_at_location(
        worth_query_host::facade::WorthQueryApplicationHomeLocation::MemoryOnly,
        ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap(),
        owners.handlers.clone(),
        true,
    );
    let home = Arc::new(
        with_bootstrap_advancement_from_request(execution, |phase| {
            request.open_in_advancement(&phase)
        })
        .unwrap()
        .unwrap(),
    );
    let rail = ScriptedRail::answering(&[Outcome::Acknowledged]);
    rail.home
        .set(Arc::downgrade(&home))
        .unwrap_or_else(|_| panic!("one Home per rail"));
    home.primary_graph()
        .install_external_effect_transport(rail)
        .unwrap();
    let route = install_atomic_route(
        &home,
        Arc::new(PinnedVerifier::new("atomic-callback-audience")),
        45,
        |_| None,
    );
    let (_, scope) = pending_support::scope();
    let effect = emit_notice(&home, AtomicNoticeIntent(1234), 1234, &scope);
    let rejected = route.message(&owners, &effect, 87);
    let head = home.committed_basis_version();
    assert_eq!(receive(&home, &route, &rejected), Ok(Posture::Rejected));
    assert_eq!(receive(&home, &route, &rejected), Ok(Posture::Rejected));
    assert!(home
        .inbound()
        .observe_terminal(&route.handle, effect.token)
        .is_none());
    assert!(!home.committed_basis_version().changed_since(head));
    assert_eq!(owners.handlers.load(Ordering::SeqCst), 1);
    close(home, &execution);
}
