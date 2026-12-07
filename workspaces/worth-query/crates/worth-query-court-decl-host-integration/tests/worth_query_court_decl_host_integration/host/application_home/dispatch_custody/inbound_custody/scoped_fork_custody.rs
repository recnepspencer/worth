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
    let refused = fork.discard(&auth(home)).err().map(|(_, denial)| denial);
    assert!(
        !matches!(refused, Some(ForkDenial::UnsettledBranchEffects(_))),
        "{refused:?}"
    );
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
