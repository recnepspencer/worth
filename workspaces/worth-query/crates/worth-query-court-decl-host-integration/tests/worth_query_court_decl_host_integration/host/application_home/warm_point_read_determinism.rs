//! Repeated ordinary point reads and the canonical one-shot oracle under
//! World branch replacement. Retained read handles supply the observed basis.

use std::num::NonZeroUsize;

use serde_json::{json, Value};
use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::facade::application_entry::{
    WorthQueryApplicationQueryBatchDenial, WorthQueryApplicationReadObservation,
    WorthQueryApplicationRequestExt as _, WorthQueryApplicationRequestQueryDenial,
    WorthQueryApplicationRequestQueryDenialKind,
};
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationQueryAdmissionDenialKind, WorthQueryPrimaryGraphApplicationRuntime,
};
use worth_query_host::facade::product::{
    WorthQueryApplicationProductBranchCleanup, WorthQueryApplicationProductBranchCleanupDenial,
    WorthQueryApplicationProductBranchCloseDenial, WorthQueryProductBranch,
    WorthQueryProductBranchOwnerCleanupDenial,
};
use worth_query_host::facade::publication::domain_computation::WorthQueryPublishedApplicationResult;
use worth_query_testkit_host::facade::host::application_entry_current_read as current_read;

const FIXTURE: &str = "payload";

type Refusal = (
    WorthQueryApplicationRequestQueryDenialKind,
    Option<WorthQueryApplicationQueryAdmissionDenialKind>,
);
type Observed = (current_read::schema::IntentQueryResult, u64);

#[test]
fn warm_point_read_matches_canonical_reads_across_recreated_branch_occurrences() {
    let world = current_read::CourtroomWorld::publish("ready");
    let seeds = std::env::var("WORTH_DST_SEEDS")
        .map(|value| value.parse::<u64>().expect("numeric seed count"))
        .unwrap_or(256);
    for seed in 0..seeds {
        exercise_occurrence(&world, seed);
    }
}

fn exercise_occurrence(world: &current_read::CourtroomWorld, seed: u64) {
    let name = format!("point-dst-{seed}");
    let application = &world.application;
    let branch = fork(application, &name);
    let scope = current_read::world::request_scope();
    let adapter = current_read::world::admit_identity_adapter(application.installed_schema());
    let principal = current_read::block_on(adapter.authenticate((), &scope)).unwrap();
    let request = application.request(&principal, &scope).on_branch(branch);
    let pinned = application
        .with_host_advancement(|phase| request.retain_read(&phase))
        .expect("host phase")
        .expect("pin the original branch head");

    let intent = || current_read::TemporalIntentReadRequest {
        identity: "intent-1".into(),
    };
    let read = |branch, pin: Option<&WorthQueryApplicationReadObservation>| {
        let request = application.request(&principal, &scope).on_branch(branch);
        let query = || match pin {
            Some(original) => request.at(original).query(intent()),
            None => request.query(intent()),
        };
        let warm = observe(query().execute());
        // Reading through a retained observation disables live-head principal
        // reuse. Pin the current head when the warm caller did not pin one.
        let current;
        let oracle_pin = match pin {
            Some(pin) => pin,
            None => {
                current = application
                    .with_host_advancement(|phase| request.retain_read(&phase))
                    .expect("host phase")
                    .expect("pin the oracle head");
                &current
            }
        };
        let cold = observe(
            request
                .at(oracle_pin)
                .query(intent())
                .limit_results(NonZeroUsize::MIN)
                .execute(),
        );
        assert_eq!(
            warm, cold,
            "seed {seed}: values, basis, and denial must agree"
        );
        warm
    };

    let mut trace = vec![step("Init", 0, 1, 1), step("Pin", 0, 1, 1)];
    let initial = assert_observed(read(branch, None), FIXTURE, &pinned, seed);
    trace.push(answer("LiveRead", 1, 1, 1, initial));
    let random = splitmix(seed);
    let commit_id = 2 + random % 3;
    let input = (commit_id * 7).to_string();
    world
        .change_input_on_branch(branch, &input)
        .require_committed()
        .expect("write on the original occurrence");
    let written = application
        .with_host_advancement(|phase| request.retain_read(&phase))
        .expect("host phase")
        .expect("observe the written head");
    assert_ne!(pinned.selected_commit(), written.selected_commit());
    trace.push(step("Commit", commit_id, 1, commit_id));

    for is_pinned in [random & 8 == 0, random & 8 != 0] {
        let (datum, expected, action, selected) = if is_pinned {
            (Some(&pinned), FIXTURE, "PinnedRead", 1)
        } else {
            (None, input.as_str(), "LiveRead", commit_id)
        };
        let basis = datum.unwrap_or(&written);
        let result = assert_observed(read(branch, datum), expected, basis, seed);
        trace.push(answer(action, 1, commit_id, selected, result));
    }
    drop(written);

    if random & 16 != 0 {
        world.revoke_principal_on_branch(branch);
        trace.push(step("RevokePrincipal", 0, 1, commit_id));
        for (pin, action) in [(None, "LiveRead"), (Some(&pinned), "PinnedRead")] {
            let denial = read(branch, pin).expect_err("live principal admission must refuse");
            assert_eq!(
                denial,
                (
                    WorthQueryApplicationRequestQueryDenialKind::PrincipalResolution,
                    None
                )
            );
            trace.push(refusal(action, 1, commit_id, "PrincipalResolution"));
        }
    }

    let cleanup = retire_while_pinned(application, branch);
    trace.push(step("Delete", 0, 1, commit_id));
    let recreated = fork(application, &name);
    trace.push(step("Recreate", 0, 2, 1));
    let request = application.request(&principal, &scope).on_branch(recreated);
    let current = application
        .with_host_advancement(|phase| request.retain_read(&phase))
        .expect("host phase")
        .expect("observe the replacement");
    assert_eq!(pinned.branch_identity(), current.branch_identity());
    assert_ne!(pinned.branch_incarnation(), current.branch_incarnation());

    let live = assert_observed(read(recreated, None), FIXTURE, &current, seed);
    trace.push(answer("LiveRead", 2, 1, 1, live));
    let old = read(recreated, Some(&pinned)).expect_err("the original pin is foreign");
    assert_eq!(
        old,
        (
            WorthQueryApplicationRequestQueryDenialKind::Admission,
            Some(WorthQueryApplicationQueryAdmissionDenialKind::ForeignBasis),
        )
    );
    trace.push(refusal("PinnedRead", 2, 1, "ForeignBasis"));
    let batch = application
        .with_host_advancement(|phase| {
            request
                .at(&pinned)
                .query_batch(vec![intent()])
                .execute(&phase)
        })
        .expect("host phase")
        .map(|published| published.items()[0].rows().to_vec());
    let Err(WorthQueryApplicationQueryBatchDenial::Item {
        index: 0,
        cause: WorthQueryApplicationRequestQueryDenial::Admission(denial),
    }) = batch
    else {
        panic!("seed {seed}: retained batch must refuse the original occurrence: {batch:?}");
    };
    assert_eq!(
        denial.kind(),
        WorthQueryApplicationQueryAdmissionDenialKind::ForeignBasis
    );

    if random & 32 != 0 {
        world.revoke_principal_on_branch(recreated);
        trace.push(step("RevokePrincipal", 0, 2, 1));
        let denial = read(recreated, Some(&pinned))
            .expect_err("principal resolution precedes retained occurrence admission");
        assert_eq!(
            denial,
            (
                WorthQueryApplicationRequestQueryDenialKind::PrincipalResolution,
                None
            )
        );
        trace.push(refusal("PinnedRead", 2, 1, "PrincipalResolution"));
    }
    drop((pinned, current));
    application
        .with_host_advancement(|phase| cleanup.retry_in_advancement(&phase))
        .expect("host phase")
        .expect("retired occurrence releases history after the old pin drops");
    close(application, recreated);
    write_trace(seed, trace);
}

fn observe<Q>(
    result: Result<
        WorthQueryPublishedApplicationResult<Q, current_read::schema::IntentQueryResult>,
        WorthQueryApplicationRequestQueryDenial,
    >,
) -> Result<Observed, Refusal> {
    result
        .map(|result| {
            let [row] = result.rows() else {
                panic!("expected one point-read row")
            };
            (row.clone(), result.receipt().inspect().basis().version())
        })
        .map_err(|denial| {
            let kind = denial.kind();
            let admission = match denial {
                WorthQueryApplicationRequestQueryDenial::Admission(admission) => {
                    Some(admission.kind())
                }
                _ => None,
            };
            (kind, admission)
        })
}

fn assert_observed(
    result: Result<Observed, Refusal>,
    expected_input: &str,
    expected_basis: &WorthQueryApplicationReadObservation,
    seed: u64,
) -> u64 {
    let (row, version) = result.unwrap_or_else(|denial| panic!("seed {seed}: {denial:?}"));
    assert_eq!(row.input, expected_input);
    assert_eq!(
        version,
        expected_basis.relational_snapshot_version().as_u64()
    );
    if row.input == FIXTURE {
        7
    } else {
        row.input.parse().expect("committed numeric payload")
    }
}

fn fork(
    application: &WorthQueryPrimaryGraphApplicationRuntime<
        current_read::schema::TemporalHostSchema,
    >,
    name: &str,
) -> WorthQueryProductBranch {
    application
        .with_host_advancement(|phase| {
            application
                .branches()
                .fork(application.current_world())
                .with_reusable_name(name.to_owned())
                .components(|components| components.fork_relational().reuse_exact_signal_basis())
                .create(&phase)
        })
        .expect("host phase")
        .expect("fork the named product")
}

fn retire_while_pinned<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    branch: WorthQueryProductBranch,
) -> WorthQueryApplicationProductBranchCleanup {
    let closed = application
        .with_host_advancement(|phase| application.on_branch(branch).close(&phase))
        .expect("host phase");
    let Err(WorthQueryApplicationProductBranchCloseDenial::OwnerCleanupPending(pending)) = closed
    else {
        panic!("the original pin should keep the retired occurrence's history: {closed:?}");
    };
    assert!(matches!(
        pending.denial(),
        WorthQueryApplicationProductBranchCleanupDenial::Product(
            WorthQueryProductBranchOwnerCleanupDenial::WorldHistoryStillRetained,
        )
    ));
    pending.into_cleanup()
}

fn close<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    branch: WorthQueryProductBranch,
) {
    application
        .with_host_advancement(|phase| application.on_branch(branch).close(&phase))
        .expect("host phase")
        .expect("retire the named product");
}

fn splitmix(seed: u64) -> u64 {
    let mut mixed = seed.wrapping_add(0x9e3779b97f4a7c15);
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d049bb133111eb);
    mixed ^ (mixed >> 31)
}

fn step(took: &str, argument: u64, incarnation: u64, head: u64) -> Value {
    json!({
        "took": took, "argument": argument, "lifecycleIncarnation": incarnation,
        "head": head, "denial": "", "selected": 0, "value": 0, "secret": -1,
    })
}

fn answer(took: &str, incarnation: u64, head: u64, selected: u64, value: u64) -> Value {
    let mut state = step(took, 0, incarnation, head);
    state["selected"] = json!(selected);
    state["value"] = json!(value);
    state
}

fn refusal(took: &str, incarnation: u64, head: u64, denial: &str) -> Value {
    let mut state = step(took, 0, incarnation, head);
    state["denial"] = json!(denial);
    state
}

fn write_trace(seed: u64, states: Vec<Value>) {
    if let Some(directory) = std::env::var_os("WORTH_DST_TRACE_DIR") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let trace = json!({
            "#meta": {"format": "ITF"},
            "vars": ["took", "argument", "lifecycleIncarnation", "head", "denial", "selected", "value", "secret"],
            "states": states,
        });
        std::fs::write(
            directory.join(format!("point-read-{seed}.itf.json")),
            trace.to_string(),
        )
        .expect("write seeded trace");
    }
}
