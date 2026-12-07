//! Observe a declared effect's native commit and record across World cutover.
use super::*;
use serde_json::{json, Value};
use std::num::NonZeroUsize;
use std::time::Duration;
use worth_execution::ExecutionRequest;
use worth_query_host::facade::application_entry::WorthQueryApplicationRequestMutationDenial;

#[test]
fn a_native_record_and_commit_reopen_together_before_world_selects_them() {
    run_at_cutover(Cutover::BeforeCompare);
}

#[test]
fn abandoning_after_publication_recovers_both_commit_and_record() {
    run_at_cutover(Cutover::Published);
}

#[test]
fn a_cancelled_committing_request_releases_the_uncontacted_fork_effect() {
    use dispatch::{inbound_action::InboundNoticeIntent, notify::BalanceNoticeEffect};
    use worth_query_host::facade::{
        forks::{AuthContext, ForkSpec},
        primary_graph::WorthQueryExternalDispatchPreparationDenial,
        runtime::ExecutionAllocationPolicy,
    };

    let location = dispatch::location();
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = ExecutionRequest::leased(&lease);
    let rail = ScriptedRail::answering(&[]);
    let home = open(&location, execution, &Arc::default(), true, &rail);
    let (cancel, scope) = pending_support::scope();
    let graph = home.primary_graph();
    let principal =
        identity::inspection_authentication::authenticate(graph.installed_schema(), &scope);
    let fork = home
        .session(&principal)
        .branches()
        .fork_environment(
            ForkSpec::scoped_live("cancelled").admit(BalanceNoticeEffect::reference()),
        )
        .expect("the seeded principal may send the scoped effect");
    let session = fork.session(&principal, &scope).unwrap();
    let pause = graph.pause_after_commit_before_answer_for_test();
    let outcome = std::thread::scope(|threads| {
        let controller = threads.spawn(move || {
            let reached = pause.wait_until_reached(Duration::from_secs(20));
            cancel.cancel();
            pause.release();
            assert!(
                reached,
                "World published the effect before the request was cancelled"
            );
        });
        let outcome = session
            .request(&scope)
            .advanced()
            .mutate(InboundNoticeIntent(31))
            .without_source()
            .idempotency(&0x8b02)
            .execute_in_program(home.runtime(), ExecutionAllocationPolicy::SystemAllocation);
        controller.join().unwrap();
        outcome.expect("the committed effect still reports its dispatch refusal")
    });
    assert!(
        matches!(
            outcome
                .receipt()
                .unwrap()
                .external_dispatch_preparation_denial(),
            Some(WorthQueryExternalDispatchPreparationDenial::OwnerReadDenied(_))
        ),
        "{outcome:?}"
    );
    assert!(rail.contacts().is_empty());
    drop(session);
    fork.discard(&AuthContext::new(principal, &pending_support::scope().1))
        .expect("no provider could have observed a request");
}

#[derive(Clone, Copy)]
enum Cutover {
    BeforeCompare,
    Published,
}

impl Cutover {
    fn barrier(self) -> &'static str {
        match self {
            Self::BeforeCompare => "before_compare",
            Self::Published => "published",
        }
    }
}

fn run_at_cutover(cutover: Cutover) {
    let location = dispatch::location();
    let handlers = Arc::new(AtomicUsize::new(0));
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = ExecutionRequest::leased(&lease);
    let rail = ScriptedRail::answering(&[Outcome::LostResponse]);
    let home = open(&location, execution, &handlers, true, &rail);
    let before = observed(&home, &execution);
    let initial = before.relative_state("opened", before);
    assert_eq!(before.outbox_rows, 0);
    match cutover {
        Cutover::BeforeCompare => stop_at_compare(&home),
        Cutover::Published => {
            let (_, scope) = pending_support::scope();
            let outcome = execute_notice(&home, &scope);
            assert!(
                matches!(
                    outcome,
                    Ok(WorthQueryApplicationMutationOutcome::Committed { result: 31, .. })
                ),
                "{outcome:?}"
            );
        }
    }
    let stopped = observed(&home, &execution);
    let expected = matches!(cutover, Cutover::Published);
    assert_eq!(stopped.world != before.world, expected);
    assert_ne!(
        stopped.native, before.native,
        "Relational has committed before World compare"
    );
    assert_eq!(stopped.outbox_rows, 1);
    assert_eq!(handlers.load(Ordering::Acquire), 1);
    let at_barrier = stopped.relative_state(cutover.barrier(), before);
    // Skip graceful close, which would flush pending maintenance.
    drop(home);
    let rail = ScriptedRail::answering(&[]);
    let home = open(&location, execution, &handlers, false, &rail);
    let reopened = observed(&home, &execution);
    assert_eq!(reopened.world, stopped.world);
    assert_eq!(reopened.native, stopped.native);
    assert_eq!(reopened.outbox_rows, stopped.outbox_rows);
    assert!(rail.contacts().is_empty());
    write_itf(
        cutover,
        [
            initial,
            at_barrier,
            reopened.relative_state("reopened", before),
        ],
    );
    Arc::into_inner(home)
        .expect("exclusive reopened Home")
        .close(&execution)
        .unwrap_or_else(|cause| panic!("recovered Home closes: {cause:?}"))
        .reclaim();
}

fn stop_at_compare(home: &Home) {
    let (cancel, scope) = pending_support::scope();
    let pause = home
        .primary_graph()
        .world_operation_control_for_test()
        .pause_before_product_compare_for_test(NonZeroUsize::MIN);
    std::thread::scope(|threads| {
        let controller = threads.spawn(move || {
            let reached = pause.wait_until_reached(Duration::from_secs(20));
            cancel.cancel();
            pause.release();
            assert!(reached, "the original native member reaches World compare");
        });
        let outcome = execute_notice(home, &scope);
        controller.join().unwrap();
        assert!(
            !matches!(
                outcome,
                Ok(WorthQueryApplicationMutationOutcome::Committed { .. })
            ),
            "{outcome:?}"
        );
    });
}

fn execute_notice(
    home: &Home,
    scope: &WorthQueryRequestScope,
) -> Result<WorthQueryApplicationMutationOutcome<(), u64>, WorthQueryApplicationRequestMutationDenial>
{
    let runtime = home.runtime();
    let principal = identity::inspection_authentication::authenticate(
        runtime.runtime().installed_schema(),
        scope,
    );
    runtime
        .request(&principal, scope)
        .advanced()
        .mutate(NotifyAccountBalance { balance: 31 })
        .without_source()
        .idempotency(&0x8b01)
        .execute_in_program(
            runtime,
            worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
        )
}

#[derive(Clone, Copy)]
struct Observation {
    world: u64,
    native: worth_relational::facade::history::CommitId,
    outbox_rows: usize,
}

impl Observation {
    fn relative_state(self, barrier: &str, before: Self) -> Value {
        json!({
            "barrier": barrier,
            "nativeCommit": self.native != before.native,
            "worldSelected": self.world != before.world,
            "outboxRows": self.outbox_rows.checked_sub(before.outbox_rows).unwrap(),
        })
    }
}

fn observed(home: &Home, execution: &ExecutionRequest<'_, '_>) -> Observation {
    let branches = home.installed_product_branches(execution).unwrap();
    let [main] = branches.branches() else {
        panic!("the court installs one World reference");
    };
    let (native, outbox_rows) = home
        .primary_graph()
        .primary_provider_for_test()
        .native_commit_and_outbox_count_for_test(execution)
        .unwrap();
    Observation {
        world: main.selected_commit().ordinal(),
        native: native.expect("the dispatch Home has a seeded native head"),
        outbox_rows,
    }
}

fn write_itf(cutover: Cutover, states: [Value; 3]) {
    let Some(directory) = std::env::var_os("WORTH_COMMIT_EFFECTS_ITF") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    let trace = json!({
        "#meta": { "format": "ITF", "source": "Directory Home commit/outbox court" },
        "vars": ["barrier", "nativeCommit", "worldSelected", "outboxRows"],
        "states": states,
    });
    std::fs::write(
        directory.join(format!("commit-effects-{}.itf.json", cutover.barrier())),
        serde_json::to_vec_pretty(&trace).unwrap(),
    )
    .unwrap();
}
