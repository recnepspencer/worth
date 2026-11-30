//! A callback answers only an effect its environment could have sent.
use super::*;
use dispatch::inbound_action::InboundNoticeIntent;
use worth_foundational::facade::OutboundDecision;
use worth_query_host::facade::forks::{Fork, ForkSpec, Sandboxed};

/// The effect one sandboxed commit kept, as its owner would answer it.
fn emit_in(home: &Home, fork: &Fork<DispatchHomeProgram, Sandboxed>, key: u64) -> Effect {
    let (_, scope) = pending_support::scope();
    let principal = identity::inspection_authentication::authenticate(
        home.primary_graph().installed_schema(),
        &scope,
    );
    let session = fork
        .session(&principal, &scope)
        .expect("an open fork admits its creator");
    let outcome = session
        .request(&scope)
        .advanced()
        .mutate(InboundNoticeIntent(key))
        .without_source()
        .idempotency(&key)
        .execute_in_program(
            home.runtime(),
            worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
        )
        .expect("the sandbox commits");
    let WorthQueryApplicationMutationOutcome::Committed { receipt, .. } = outcome else {
        panic!("real inbound-capable emission: {outcome:?}")
    };
    let record = receipt
        .dispatch_outbox()
        .expect("a genuine co-committed outbox");
    Effect {
        token: *record.correlation().bytes(),
        correlation: *record.correlation(),
        payload: record.payload().to_vec(),
        protocol: record.protocol_identity().clone(),
        version: record.protocol_version(),
        family: record.correlation_family().as_str().to_owned(),
        source: record.inbound().unwrap().source_identity().to_owned(),
    }
}

#[test]
fn a_callback_for_a_captured_effect_is_refused_and_one_for_a_sent_effect_is_not() {
    let owners = Owners::new();
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let (home, rail) = owners.open(execution, true, &[Outcome::Acknowledged]);
    let route = Route::install(&home, "fork-quarantine-audience");
    let (_, scope) = pending_support::scope();
    let principal = identity::inspection_authentication::authenticate(
        home.primary_graph().installed_schema(),
        &scope,
    );
    let fork = home
        .session(principal)
        .branches()
        .fork_environment(ForkSpec::sandbox("inbound"))
        .expect("the account's owner forks its Home");
    let captured = emit_in(&home, &fork, 0x8461);
    assert!(rail.contacts().is_empty(), "the sandbox sends nothing");
    assert_eq!(
        receive(&home, &route, &route.message(&owners, &captured, 91)),
        Err(Denial::EnvironmentIsolated(OutboundDecision::Capture))
    );
    let sent = emit(&home, 0x8462, &scope);
    assert_eq!(
        receive(&home, &route, &route.message(&owners, &sent, 92)),
        Ok(Posture::Performed)
    );
    assert_eq!(rail.contacts().len(), 1);
    drop(fork);
    close(home, &execution);

    let (home, rail) = owners.open(execution, false, &[]);
    let route = Route::install(&home, "fork-quarantine-audience");
    assert_eq!(
        receive(&home, &route, &route.message(&owners, &captured, 93)),
        Err(Denial::UnknownCorrelation),
        "a reopened Home knows no effect a sandbox never sent"
    );
    assert!(rail.contacts().is_empty());
}
