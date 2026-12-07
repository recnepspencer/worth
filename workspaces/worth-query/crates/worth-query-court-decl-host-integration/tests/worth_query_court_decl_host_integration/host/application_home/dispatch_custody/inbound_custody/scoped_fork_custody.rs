//! A scoped fork keeps the effects it sent until their owner answers: its
//! discard refuses, names them and changes nothing, on both media, and is
//! admitted once the answer settles them. Nothing passes to production.
use super::*;
use dispatch::{inbound_action::InboundNoticeIntent, notify::BalanceNoticeEffect};
use worth_query_host::facade::forks::{AuthContext, Fork, ForkDenial, ForkSpec, Live};

type Scoped = Fork<DispatchHomeProgram, Live>;

fn principal(
    home: &Home,
) -> worth_query_host::facade::admission::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal<
    DispatchHomeSchema,
>{
    let (_, scope) = pending_support::scope();
    identity::inspection_authentication::authenticate(
        home.primary_graph().installed_schema(),
        &scope,
    )
}

/// The effect one inbound-capable commit in `fork` sent, as its owner would
/// answer it.
fn emit_in(home: &Home, fork: &Scoped, key: u64) -> Effect {
    let (_, scope) = pending_support::scope();
    let principal = principal(home);
    let session = fork
        .session(&principal, &scope)
        .expect("its creator acts in it");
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
        .expect("the scoped fork commits");
    let WorthQueryApplicationMutationOutcome::Committed { receipt, .. } = outcome else {
        panic!("real inbound-capable emission: {outcome:?}")
    };
    assert!(
        receipt.external_dispatch_preparation_denial().is_none(),
        "the class is admitted"
    );
    outbox_effect(
        receipt
            .dispatch_outbox()
            .expect("a genuine co-committed outbox"),
    )
}

fn outbox_effect(
    record: &worth_query_host::facade::primary_graph::WorthQueryDispatchOutboxRecord,
) -> Effect {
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

fn auth(home: &Home) -> AuthContext<DispatchHomeSchema> {
    AuthContext::new(principal(home), &pending_support::scope().1)
}

/// The fork's custody of what it sent, on one Home.
fn kept_until_settled(owners: &Owners, home: &Home, rail: &ScriptedRail) {
    let route = Route::install(home, "scoped-custody-audience");
    let fork = home
        .session(principal(home))
        .branches()
        .fork_environment(ForkSpec::scoped_live("custody").admit(BalanceNoticeEffect::reference()))
        .expect("the account's owner may send balance notices from a fork");
    let effect = emit_in(home, &fork, 0x8471);
    assert_eq!(
        rail.contacts().len(),
        1,
        "the admitted class reached its owner"
    );

    let (fork, refused) = fork
        .discard(&auth(home))
        .expect_err("the effect is unsettled");
    assert!(
        matches!(&refused, ForkDenial::UnsettledBranchEffects(tokens) if tokens == &[effect.token]),
        "{refused:?}"
    );
    let reopened = home
        .session(principal(home))
        .branches()
        .open_fork::<Live>("custody");
    assert!(reopened.is_ok(), "the refused discard changed nothing");
    drop(reopened);

    assert_eq!(
        receive(home, &route, &route.message(owners, &effect, 91)),
        Ok(Posture::Performed),
        "the owner answers what the fork sent"
    );
    // Settled, the discard is admitted: the lease ends now and the branch is
    // released once no retained history still reads it.
    fork.discard(&auth(home))
        .unwrap_or_else(|(_, denial)| panic!("settled fork could not discard: {denial:?}"));
    assert!(matches!(
        home.session(principal(home))
            .branches()
            .open_fork::<Live>("custody")
            .err(),
        Some(ForkDenial::ForkExpired | ForkDenial::NotFound)
    ));
    assert_eq!(
        rail.contacts().len(),
        1,
        "production inherits nothing to send"
    );
}

#[test]
fn a_scoped_fork_is_kept_until_its_sent_effect_settles() {
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let owners = Owners::new();
    let (home, rail) = owners.open_memory(execution, &[Outcome::Acknowledged]);
    kept_until_settled(&owners, &home, &rail);

    let owners = Owners::new();
    let (home, rail) = owners.open(execution, true, &[Outcome::Acknowledged]);
    kept_until_settled(&owners, &home, &rail);
}

#[test]
fn a_reopened_scoped_fork_keeps_custody_of_a_sent_effect() {
    let owners = Owners::new();
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let (home, rail) = owners.open(execution, true, &[Outcome::Acknowledged]);
    let route = Route::install(&home, "scoped-reopen");
    let fork = home
        .session(principal(&home))
        .branches()
        .fork_environment(ForkSpec::scoped_live("reopen").admit(BalanceNoticeEffect::reference()))
        .expect("the forker holds the class grant");
    let effect = emit_in(&home, &fork, 0x8473);
    let body = route.message(&owners, &effect, 92);
    assert_eq!(rail.contacts().len(), 1);
    drop(fork);
    close(home, &execution);

    let (home, rail) = owners.open(execution, false, &[]);
    let route = Route::install(&home, "scoped-reopen");
    assert_eq!(route.message(&owners, &effect, 92), body);
    let fork = home
        .session(principal(&home))
        .branches()
        .open_fork::<Live>("reopen")
        .expect("the fork opens again");
    let (fork, refusal) = fork
        .discard(&auth(&home))
        .expect_err("the send is still unsettled");
    assert!(matches!(
        refusal,
        ForkDenial::UnsettledBranchEffects(tokens) if tokens == [effect.token]
    ));
    assert_eq!(receive(&home, &route, &body), Ok(Posture::Performed));
    fork.discard(&auth(&home))
        .unwrap_or_else(|(_, denial)| panic!("settled fork could not discard: {denial:?}"));
    assert!(rail.contacts().is_empty(), "settlement sends nothing again");
}

#[test]
fn revocation_before_contact_leaves_no_outstanding_fork_effect() {
    use dispatch::audit::NotifyAccountAudit;
    use worth_foundational::facade::OutboundDecision;
    use worth_query_host::facade::primary_graph::WorthQueryExternalDispatchPreparationDenial;
    use worth_query_host::facade::runtime::ExecutionAllocationPolicy;

    let owners = Owners::new();
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let (home, rail) = owners.open_memory(execution, &[Outcome::Completed]);
    let (_, scope) = pending_support::scope();
    let principal = principal(&home);
    let live = home.session(&principal);
    let fork = live
        .branches()
        .fork_environment(ForkSpec::scoped_live("revoked").admit(BalanceNoticeEffect::reference()))
        .expect("the forker initially holds the class grant");
    let production = live
        .request(&scope)
        .advanced()
        .mutate(NotifyAccountAudit { balance: 8 })
        .without_source()
        .idempotency(&0x8474)
        .execute_in_program(home.runtime(), ExecutionAllocationPolicy::SystemAllocation)
        .expect("production changes the balance");
    assert!(production.receipt().is_some());

    let session = fork.session(&principal, &scope).unwrap();
    let refused = session
        .request(&scope)
        .advanced()
        .mutate(InboundNoticeIntent(0x8475))
        .without_source()
        .idempotency(&0x8475)
        .execute_in_program(home.runtime(), ExecutionAllocationPolicy::SystemAllocation)
        .expect("the fork can still commit");
    let receipt = refused
        .receipt()
        .expect("a committed effect was quarantined");
    assert!(matches!(
        receipt.external_dispatch_preparation_denial(),
        Some(
            WorthQueryExternalDispatchPreparationDenial::EnvironmentIsolated(
                OutboundDecision::EffectQuarantinedByForkPolicy
            )
        )
    ));
    assert_eq!(
        rail.contacts().len(),
        1,
        "only production contacted the rail"
    );
    let effect = outbox_effect(
        receipt
            .dispatch_outbox()
            .expect("a genuine co-committed outbox"),
    );
    let route = Route::install(&home, "scoped-revoked");
    assert_eq!(
        receive(&home, &route, &route.message(&owners, &effect, 94)),
        Err(Denial::EnvironmentIsolated(
            OutboundDecision::EffectQuarantinedByForkPolicy
        )),
        "a signed answer cannot settle an effect that never reached its owner"
    );
    drop(session);
    fork.discard(&auth(&home))
        .unwrap_or_else(|(_, denial)| panic!("an unsent effect kept the fork: {denial:?}"));
}

#[test]
fn an_expired_fork_awaiting_settlement_does_not_hold_up_other_leases() {
    use worth_query_host::facade::forks::BranchLease;

    let owners = Owners::new();
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let (home, rail) = owners.open(execution, true, &[Outcome::Acknowledged]);
    let route = Route::install(&home, "scoped-expiry");
    let live = home.session(principal(&home));
    let branches = live.branches();
    let lease = BranchLease::lasting(Duration::from_secs(1));
    let idle = branches
        .fork_environment(ForkSpec::scoped_live("idle").lease(lease))
        .expect("the idle fork starts before expiry");
    let pending = branches
        .fork_environment(
            ForkSpec::scoped_live("pending")
                .admit(BalanceNoticeEffect::reference())
                .lease(lease),
        )
        .expect("the forker holds the class grant");
    let effect = emit_in(&home, &pending, 0x8476);
    assert_eq!(rail.contacts().len(), 1);
    drop((idle, pending));
    owners.now.advance(Duration::from_secs(2));

    let maintenance = branches
        .maintain_forks()
        .expect("maintenance can release the idle fork");
    assert_eq!(maintenance.leases_ended, 2);
    assert_eq!(maintenance.released, 1);
    assert_eq!(maintenance.draining, 1);
    assert_eq!(
        receive(&home, &route, &route.message(&owners, &effect, 93)),
        Ok(Posture::Performed)
    );
    let maintenance = branches
        .maintain_forks()
        .expect("settlement releases the expired fork");
    assert_eq!(maintenance.released, 1);
}
