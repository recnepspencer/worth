//! What a fork reopens as after a dry run stopped at each durable barrier,
//! written for the Lean conformance executable (`proofs/lean/semantic_git`,
//! `DryRunAtomic`) to `<WORTH_SEMANTIC_GIT_TRACE_DIR>/dry_run.ndjson`.
use std::sync::Mutex;

use super::*;

/// How a reopened fork opens: as itself, only as a dry run, or not yet.
fn opened(result: Result<Sandbox, ForkDenial>) -> &'static str {
    match result {
        Ok(_) => "intact",
        Err(ForkDenial::DryRunOnly) => "dry_run_only",
        Err(ForkDenial::MigrationUnsettled) => "migration_unsettled",
        Err(other) => panic!("a reopened fork opens or names its run: {other}"),
    }
}

/// Reopen the Home, then ask in order whether the fork is a dry run, what it
/// opens as, and what it opens as once more.
fn observe(world: World, closed: bool, case: &str, steps: &str, trace: &Mutex<String>) {
    let world = world.reopened(closed);
    let dry_run = world.open_dry_run(case).is_ok();
    let first = opened(world.open_fork(case));
    let again = opened(world.open_fork(case));
    let medium = if world.path.is_some() {
        "directory"
    } else {
        "memory"
    };
    trace.lock().unwrap().push_str(&format!(
        "{{\"case\":\"{case}\",\"medium\":\"{medium}\",\"closed\":{closed},\"steps\":[{steps}],\"dry_run\":{dry_run},\"opened\":[\"{first}\",\"{again}\"]}}\n"
    ));
    assert_eq!(world.spy.0.load(Ordering::SeqCst), 0);
}

#[test]
fn every_dry_run_barrier_reopens_one_generation() {
    let trace = Mutex::new(String::new());
    for closed in [true, false] {
        on_each_medium(|world| {
            drop(world.fork("untouched"));
            observe(world, closed, "untouched", "", &trace);
        });
        on_each_medium(|world| {
            let fork = world.fork("stopped");
            let auth = world.auth();
            let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                let plan = Plan::new(64).migrating(|_, _, _| panic!("the process is lost"));
                drop(fork.into_dry_run::<RetentionProgramP1>(&auth, plan));
            }));
            assert!(stopped.is_err());
            observe(world, closed, "stopped", "\"prepare\"", &trace);
        });
        on_each_medium(|world| {
            assert_eq!(
                world.set(world.main(), P0_ONLY, 1),
                RetentionVerdict::Performed(P0_ONLY)
            );
            let (fork, denial) = world
                .fork("refused")
                .into_dry_run::<RetentionProgramP1>(&world.auth(), Plan::new(64))
                .map(|_| ())
                .expect_err("a record breaks the successor's rule");
            assert!(matches!(denial, ForkDenial::MigrationRefused(_)));
            drop(fork);
            observe(world, closed, "refused", "\"prepare\",\"void\"", &trace);
        });
        on_each_medium(|world| {
            let (dry_run, _) = world
                .fork("published")
                .into_dry_run::<RetentionProgramP1>(&world.auth(), Plan::new(64))
                .map_err(|(_, denial)| denial)
                .expect("the dry run happens");
            drop(dry_run);
            observe(
                world,
                closed,
                "published",
                "\"prepare\",\"publish\"",
                &trace,
            );
        });
    }
    let trace = trace.into_inner().unwrap();
    if let Some(dir) = std::env::var_os("WORTH_SEMANTIC_GIT_TRACE_DIR") {
        std::fs::write(std::path::Path::new(&dir).join("dry_run.ndjson"), trace).unwrap();
    }
}
