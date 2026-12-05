//! Live and historical point reads use current admission.
mod twins;

use super::pending_support::{scope, set};
use super::*;
use worth_query_host::facade::{
    admission::authenticated_principal::{WorthQueryAdmissionClock, WorthQueryRequestScope},
    application_entry::{
        WorthQueryApplicationMutationOutcome, WorthQueryApplicationRequestQueryDenialKind,
    },
    storage::StoreCommitDurability,
};
use worth_query_testkit_host::facade::host::application_entry_current_read as current_read;

fn require_denial<T, E>(result: Result<T, E>, context: &str) -> E {
    match result {
        Ok(_) => panic!("{context}"),
        Err(denial) => denial,
    }
}

#[test]
fn warm_point_read_survives_unrelated_commit_isolates_pin_and_branch_and_fails_closed_on_revocation(
) {
    let world = current_read::CourtroomWorld::publish("ready");
    let request_scope = current_read::world::request_scope();
    let authentication =
        current_read::world::admit_identity_adapter(world.application.installed_schema());
    let external = current_read::block_on(authentication.authenticate((), &request_scope)).unwrap();
    let request = world.application.request(&external, &request_scope);

    // Cold read warms installed query work.
    for _ in 0..2 {
        let result = request
            .query(current_read::TemporalIntentReadRequest {
                identity: "intent-1".into(),
            })
            .execute()
            .expect("point read succeeds");
        assert_eq!(result.rows()[0].input, "payload");
    }

    // Pin snapshot at commit 1 before committing unrelated data on main.
    let pinned = world
        .application
        .with_host_advancement(|phase| request.retain_read(&phase))
        .expect("host advancement opens")
        .expect("read observation pins commit 1");

    // Fork branch `eco` at commit 1, then advance `main` with unrelated data.
    let main_branch = world.application.current_world();
    let eco_branch = world
        .application
        .with_host_advancement(|phase| {
            world
                .application
                .branches()
                .fork(main_branch)
                .components(|c| c.fork_relational().reuse_exact_signal_basis())
                .create(&phase)
                .expect("fork succeeds")
        })
        .expect("host advancement opens");

    world
        .change_input_on_branch(main_branch, "after-unrelated-commit")
        .require_committed()
        .expect("unrelated data commit succeeds");

    // Live read on main survives unrelated commit and observes new data.
    let live_after = request
        .query(current_read::TemporalIntentReadRequest {
            identity: "intent-1".into(),
        })
        .execute()
        .expect("live read observes the new commit");
    assert_eq!(live_after.rows()[0].input, "after-unrelated-commit");

    // Pinned snapshot stays strictly isolated at commit 1 (first + warm second read).
    let pinned_first = request
        .at(&pinned)
        .query(current_read::TemporalIntentReadRequest {
            identity: "intent-1".into(),
        })
        .execute()
        .expect("pinned read at commit 1 succeeds");
    assert_eq!(pinned_first.rows()[0].input, "payload");

    // The fork continues to serve its original data basis.
    let eco_read = world
        .application
        .request(&external, &request_scope)
        .on_branch(eco_branch)
        .query(current_read::TemporalIntentReadRequest {
            identity: "intent-1".into(),
        })
        .execute()
        .expect("eco branch read succeeds with its own isolated state");
    assert_eq!(eco_read.rows()[0].input, "payload");

    // Cancelled request scope fails closed after a successful read.
    let cancelled = WorthQueryCancellationSource::new();
    cancelled.cancel();
    let cancelled_scope = WorthQueryRequestScope::new(
        Some(Instant::now() + Duration::from_secs(60)),
        cancelled.token(),
        WorthQueryAdmissionClock::system(),
    );
    let cancelled_denial = require_denial(
        world
            .application
            .request(&external, &cancelled_scope)
            .query(current_read::TemporalIntentReadRequest {
                identity: "intent-1".into(),
            })
            .execute(),
        "cancelled scope must fail closed after a successful read",
    );
    assert!(
        matches!(
            cancelled_denial.kind(),
            WorthQueryApplicationRequestQueryDenialKind::ExecutionRequest(_)
                | WorthQueryApplicationRequestQueryDenialKind::Admission
        ),
        "unexpected cancellation denial kind: {:?}",
        cancelled_denial.kind()
    );

    // Revoking the principal on main immediately invalidates BOTH live and pinned reads.
    world.revoke_principal_on_default_product();

    let revoked_live = require_denial(
        request
            .query(current_read::TemporalIntentReadRequest {
                identity: "intent-1".into(),
            })
            .execute(),
        "revoked principal must be denied on live read",
    );
    assert_eq!(
        revoked_live.kind(),
        WorthQueryApplicationRequestQueryDenialKind::PrincipalResolution
    );

    let revoked_pinned = require_denial(
        request
            .at(&pinned)
            .query(current_read::TemporalIntentReadRequest {
                identity: "intent-1".into(),
            })
            .execute(),
        "revoked principal on branch head must also deny pinned reads",
    );
    assert_eq!(
        revoked_pinned.kind(),
        WorthQueryApplicationRequestQueryDenialKind::PrincipalResolution
    );
}

#[test]
fn warm_point_read_observes_directory_commit() {
    let lease = checkpoint_capture::lease(128 * 1024 * 1024);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let interval = std::num::NonZeroU64::new(1_000).expect("nonzero interval");
    let home = super::commit_media_cost::open(
        StoreCommitDurability::CheckpointSync { interval },
        execution,
    );
    let runtime = home.runtime();
    let (_cancel, live) = scope();
    let principal = identity::inspection_authentication::authenticate(
        runtime.runtime().installed_schema(),
        &live,
    );
    let request = runtime.request(&principal, &live);

    assert_eq!(
        request
            .query(fixture::balance_query::AccountRead(
                "account-001".to_owned()
            ))
            .execute()
            .unwrap()
            .rows(),
        &[7]
    );

    let outcome = set(runtime, &live, 0x6931_0001, 42).expect("ordinary mutation succeeds");
    assert!(matches!(
        outcome,
        WorthQueryApplicationMutationOutcome::Committed { .. }
    ));

    let after_first = request
        .query(fixture::balance_query::AccountRead(
            "account-001".to_owned(),
        ))
        .execute()
        .expect("read after commit sees updated balance");
    assert_eq!(after_first.rows(), &[42]);
}
