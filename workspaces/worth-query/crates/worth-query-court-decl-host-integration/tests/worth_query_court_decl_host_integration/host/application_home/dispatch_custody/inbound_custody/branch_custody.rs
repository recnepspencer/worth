//! S22 and M17: a branch whose effect awaits its callback is refused a merge until
//! the callback settles it, and a commit that sent an effect is never reverted,
//! on a Memory Home and a Directory Home alike.
use super::*;
use dispatch::inbound_action::InboundNoticeIntent;
use worth_query_host::facade::branches::{
    BranchDenial, BranchName, CherryPickParent, MergeDenial, PreviewOutcome, RefSpec,
};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;

type Session<'home> =
    worth_query_host::facade::WorthQueryHostSession<'home, DispatchHomeSchema, DispatchHomeProgram>;

/// The account's owner, who governs the Home's branches.
pub(super) fn owner<'home>(home: &'home Home, scope: &WorthQueryRequestScope) -> Session<'home> {
    let principal = identity::inspection_authentication::authenticate(
        home.primary_graph().installed_schema(),
        scope,
    );
    home.session(principal)
}

/// An inbound-capable notice committed, and sent, on `branch`.
pub(super) fn emit_on(
    home: &Home,
    branch: Branch,
    key: u64,
    scope: &WorthQueryRequestScope,
) -> Effect {
    let outcome = owner(home, scope)
        .on_branch(branch)
        .request(scope)
        .advanced()
        .mutate(InboundNoticeIntent(key))
        .without_source()
        .idempotency(&key)
        .execute_in_program(
            home.runtime(),
            worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
        )
        .expect("the branch commits");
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

/// A seeded Home and its rail on each medium in turn.
fn on_each_medium(
    outcomes: &[Outcome],
    court: impl Fn(&Owners, Arc<Home>, Arc<ScriptedRail>, worth_execution::ExecutionRequest<'_, '_>),
) {
    for directory in [false, true] {
        let owners = Owners::new();
        let lease = checkpoint_capture::lease(128 << 20);
        let execution = worth_execution::ExecutionRequest::leased(&lease);
        let (home, rail) = if directory {
            owners.open(execution, true, outcomes)
        } else {
            owners.open_memory(execution, outcomes)
        };
        court(&owners, home, rail, execution);
    }
}

/// What previewing the merge of `from` into `into` answers.
fn previewed(
    session: &Session<'_>,
    into: Branch,
    from: Branch,
) -> Result<PreviewOutcome, BranchDenial> {
    session.branches().preview_merge(into, from)
}

#[test]
fn a_branch_whose_effect_awaits_its_callback_is_admitted_once_the_callback_settles_it() {
    on_each_medium(&[Outcome::Acknowledged], awaits_its_callback);
}

fn awaits_its_callback(
    owners: &Owners,
    home: Arc<Home>,
    rail: Arc<ScriptedRail>,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) {
    let route = Route::install(&home, "branch-custody-audience");
    let (_, scope) = pending_support::scope();
    let session = owner(&home, &scope);
    let main = session.branch();
    let at = session.branches().observe(main).unwrap().revision();
    let name = BranchName::new("notify").unwrap();
    let notify = session
        .branches()
        .create_branch(main, &name, at)
        .unwrap()
        .branch();
    let effect = emit_on(&home, notify, 0x8471, &scope);
    assert_eq!(rail.contacts().len(), 1, "the branch sent its effect");

    let refused = previewed(&session, main, notify);
    assert!(
        matches!(
            refused,
            Err(BranchDenial::Merge(MergeDenial::ExternalDispatchUnsettled))
        ),
        "the callback is still owed: {refused:?}"
    );
    assert_eq!(
        session.branches().observe(main).unwrap().revision(),
        at,
        "nothing moved"
    );

    assert_eq!(
        receive(&home, &route, &route.message(owners, &effect, 71)),
        Ok(Posture::Performed)
    );
    // Settled, the branch is merged as any other: a notice changes no record of
    // the application, so the target already holds all it has.
    let settled = previewed(&session, main, notify);
    assert!(
        matches!(settled, Ok(PreviewOutcome::AlreadyCurrent)),
        "the settled branch is admitted: {settled:?}"
    );
    drop(session);
    close(home, &execution);
}

#[test]
fn a_commit_that_sent_an_effect_is_not_reverted() {
    on_each_medium(&[Outcome::Acknowledged], never_reverted);
}

fn never_reverted(
    owners: &Owners,
    home: Arc<Home>,
    rail: Arc<ScriptedRail>,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) {
    let route = Route::install(&home, "effect-rewind-audience");
    let (_, scope) = pending_support::scope();
    let session = owner(&home, &scope);
    let main = session.branch();
    let effect = emit_on(&home, main, 0x8472, &scope);
    assert_eq!(rail.contacts().len(), 1);
    // The sending commit is the head.
    let at = session.branches().observe(main).unwrap().revision();
    let sent = RefSpec::Head(main);
    let refused = session
        .branches()
        .revert_commit(main, at, &sent, CherryPickParent::Single);
    assert!(
        matches!(
            refused,
            Err(BranchDenial::Merge(MergeDenial::ExternalEffectCannotRewind))
        ),
        "what was sent is answered forward: {refused:?}"
    );
    assert_eq!(
        session.branches().observe(main).unwrap().revision(),
        at,
        "nothing moved"
    );
    assert_eq!(
        receive(&home, &route, &route.message(owners, &effect, 72)),
        Ok(Posture::Performed)
    );
    let completed = session.branches().observe(main).unwrap().revision();
    assert_ne!(completed, at);
    let refused = session.branches().revert_commit(
        main,
        completed,
        &RefSpec::Head(main),
        CherryPickParent::Single,
    );
    assert!(
        matches!(
            refused,
            Err(BranchDenial::Merge(MergeDenial::AftermathCannotRewind))
        ),
        "{refused:?}"
    );
    assert_eq!(
        session.branches().observe(main).unwrap().revision(),
        completed
    );
    drop(session);
    close(home, &execution);
}
