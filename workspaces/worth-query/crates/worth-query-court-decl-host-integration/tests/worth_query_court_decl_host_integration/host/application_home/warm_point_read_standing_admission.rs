//! Standing admission security, invalidation, pinned-snapshot isolation,
//! branch isolation, and Quint ITF trace conformance for the warm point-read
//! fast path (Issue #693, `proofs/lean/warm_point_read/`,
//! `specs/quint/warm_point_read/WarmPointReadTrace.qnt`).
//!
//! With `WORTH_DST_TRACE_DIR=<dir>`, emits
//! `<dir>/warm_point_read_standing.itf.json` for replay via:
//! `python3 tools/quint/run_quint.py trace specs/quint/warm_point_read/WarmPointReadTrace.qnt <file>`.
use super::pending_support::{scope, set};
use super::*;
use worth_query_host::facade::{
    admission::authenticated_principal::{WorthQueryAdmissionClock, WorthQueryRequestScope},
    application_entry::{
        WorthQueryApplicationMutationOutcome, WorthQueryApplicationRequestQueryDenialKind,
    },
    storage::StoreCommitDurability,
};
use worth_query_testkit_host::facade::host::{
    application_entry_current_read as current_read,
    commit_cost::measure_allocations,
};

struct TraceRecorder {
    states: Vec<String>,
}

impl TraceRecorder {
    fn new() -> Self {
        Self { states: Vec::new() }
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        took: &str,
        branch: &str,
        is_pinned: bool,
        pin_commit: i64,
        was_cache_hit: bool,
        allowed: bool,
        data_commit: i64,
        disclosed_fields: &[&str],
    ) {
        let fields_json = disclosed_fields
            .iter()
            .map(|f| format!("\"{f}\""))
            .collect::<Vec<_>>()
            .join(",");
        let idx = self.states.len();
        let state = format!(
            "{{\"#meta\":{{\"index\":{idx}}},\"took\":\"{took}\",\"branch\":\"{branch}\",\
             \"principal\":\"alice\",\"scopeEntity\":\"scope_a\",\"paramsId\":\"p1\",\
             \"role\":\"viewer\",\"duration\":3,\"planId\":\"plan_basic\",\"rowId\":\"r1\",\
             \"isPinned\":{is_pinned},\"pinCommit\":{pin_commit},\"emergencyPresent\":false,\
             \"emergencyExpiresAt\":0,\"calendarZoneValid\":true,\"now\":1,\"policyRev\":1,\
             \"wasCacheHit\":{was_cache_hit},\"outcome\":{{\"allowed\":{allowed},\
             \"dataCommit\":{data_commit},\"disclosedFields\":{{\"#set\":[{fields_json}]}},\
             \"emergencyAudited\":false}}}}"
        );
        self.states.push(state);
    }

    fn maybe_write(&self, filename: &str) {
        if let Some(dir) = std::env::var_os("WORTH_DST_TRACE_DIR") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            let trace = format!(
                "{{\"#meta\":{{\"format\":\"ITF\"}},\"vars\":[\"took\",\"branch\",\"principal\",\
                 \"scopeEntity\",\"paramsId\",\"role\",\"duration\",\"planId\",\"rowId\",\
                 \"isPinned\",\"pinCommit\",\"emergencyPresent\",\"emergencyExpiresAt\",\
                 \"calendarZoneValid\",\"now\",\"policyRev\",\"wasCacheHit\",\"outcome\"],\
                 \"states\":[\n{}\n]}}\n",
                self.states.join(",\n")
            );
            std::fs::write(dir.join(filename), trace).unwrap();
        }
    }
}

fn require_denial<T, E>(result: Result<T, E>, context: &str) -> E {
    match result {
        Ok(_) => panic!("{context}"),
        Err(denial) => denial,
    }
}

#[test]
fn warm_point_read_survives_unrelated_commit_isolates_pin_and_branch_and_fails_closed_on_revocation()
{
    let mut trace = TraceRecorder::new();
    trace.push("init", "main", false, 1, false, false, 0, &[]);

    let world = current_read::CourtroomWorld::publish("ready");
    let request_scope = current_read::world::request_scope();
    let authentication =
        current_read::world::admit_identity_adapter(world.application.installed_schema());
    let external =
        current_read::block_on(authentication.authenticate((), &request_scope)).unwrap();
    let request = world.application.request(&external, &request_scope);

    // 1. Cold read populates positive standing admission cache.
    let (cold, cold_alloc) = measure_allocations(|| {
        request
            .query(current_read::TemporalIntentReadRequest {
                identity: "intent-1".into(),
            })
            .execute()
            .expect("cold first point read succeeds")
    });
    assert_eq!(cold.rows()[0].input, "payload");
    trace.push("PointReadLive", "main", false, 1, false, true, 1, &["public_f"]);

    // 2. Warm second read hits standing cache (far fewer allocations).
    let (warm, warm_alloc) = measure_allocations(|| {
        request
            .query(current_read::TemporalIntentReadRequest {
                identity: "intent-1".into(),
            })
            .execute()
            .expect("warm standing point read succeeds")
    });
    assert_eq!(warm.rows()[0].input, "payload");
    assert!(
        warm_alloc.alloc_count < cold_alloc.alloc_count / 3,
        "warm hit must avoid cold admission/lowering: cold={cold_alloc:?}, warm={warm_alloc:?}"
    );
    trace.push("PointReadLive", "main", false, 1, true, true, 1, &["public_f"]);

    // 3. Pin snapshot at commit 1 before committing unrelated data on main.
    let pinned = world
        .application
        .with_host_advancement(|phase| request.retain_read(&phase))
        .expect("host advancement opens")
        .expect("read observation pins commit 1");
    trace.push("PinSnapshot", "main", false, 1, true, true, 1, &["public_f"]);

    // 4. Fork branch `eco` at commit 1, then advance `main` with unrelated data.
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
    trace.push("CommitUnrelatedData", "main", false, 1, true, true, 1, &["public_f"]);

    // 5. Live read on main survives unrelated commit and observes new data.
    let live_after = request
        .query(current_read::TemporalIntentReadRequest {
            identity: "intent-1".into(),
        })
        .execute()
        .expect("warm standing admission survives unrelated data commit");
    assert_eq!(live_after.rows()[0].input, "after-unrelated-commit");
    trace.push("PointReadLive", "main", false, 1, true, true, 2, &["public_f"]);

    // 6. Pinned snapshot stays strictly isolated at commit 1 (first + warm second read).
    let pinned_first = request
        .at(&pinned)
        .query(current_read::TemporalIntentReadRequest {
            identity: "intent-1".into(),
        })
        .execute()
        .expect("pinned read at commit 1 succeeds");
    assert_eq!(pinned_first.rows()[0].input, "payload");
    trace.push("PointReadPinned", "main", true, 1, false, true, 1, &["public_f"]);

    let (pinned_second, pinned_warm_alloc) = measure_allocations(|| {
        request
            .at(&pinned)
            .query(current_read::TemporalIntentReadRequest {
                identity: "intent-1".into(),
            })
            .execute()
            .expect("second pinned read hits pinned standing entry")
    });
    assert_eq!(pinned_second.rows()[0].input, "payload");
    assert!(
        pinned_warm_alloc.alloc_count < cold_alloc.alloc_count / 3,
        "second pinned read should hit standing entry: {pinned_warm_alloc:?}"
    );
    trace.push("PointReadPinned", "main", true, 1, true, true, 1, &["public_f"]);

    // 7. Branch switch reads `eco`'s own state without aliasing `main`'s cache entry.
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

    // 8. Cancelled request scope fails closed even with a warm standing entry.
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
        "cancelled scope must fail closed even with a warm standing entry",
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

    // 9. Revoking the principal on main immediately invalidates BOTH live and pinned reads.
    world.revoke_principal_on_default_product();
    trace.push("RevokeGrant", "main", false, 1, true, true, 1, &["public_f"]);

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
    trace.push("PointReadLive", "main", false, 1, false, false, 0, &[]);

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
    trace.push("PointReadPinned", "main", true, 1, false, false, 0, &[]);

    trace.maybe_write("warm_point_read_standing.itf.json");
}

#[test]
fn warm_point_read_survives_unrelated_home_commit_under_allocation_ceiling() {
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
            .query(fixture::balance_query::AccountRead("account-001".to_owned()))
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
        .query(fixture::balance_query::AccountRead("account-001".to_owned()))
        .execute()
        .expect("read after commit sees updated balance");
    assert_eq!(after_first.rows(), &[42]);

    let (after_warm, delta) = measure_allocations(|| {
        request
            .query(fixture::balance_query::AccountRead("account-001".to_owned()))
            .execute()
            .expect("warm read after commit succeeds")
    });
    assert_eq!(after_warm.rows(), &[42]);
    assert!(
        delta.alloc_count <= 30 && delta.alloc_bytes <= 4_096,
        "warm read after unrelated commit exceeded ceiling: {delta:?}"
    );
}
