//! A Directory Home recovers both independent truth sources and its branch catalog.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use worth_execution::ExecutionRequest;
use worth_query_host::facade::branches::BranchName;
use worth_query_testkit_host::facade::host::{checkpoint_capture, process_deadline};

use super::{directory, world::*};

const CHILD_PATH: &str = "WORTH_GLOBAL_SUBSTRATE_WAL_CHILD";
const TERMINATION_BOUND: Duration = Duration::from_secs(10);

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    values: [u64; 2],
    global_position: u64,
    branch_grants: [bool; 2],
    journal_heads: [u64; 2],
}

#[test]
fn checkpoint_reopen_restores_global_and_branched_state_without_hidden_branches() {
    let path = directory();
    let lease = checkpoint_capture::lease(128 * 1024 * 1024);
    let request = ExecutionRequest::leased(&lease);
    let world = World::open(Some(&path), true);
    write_both(&world);
    let before = observe(&world, &request, false);
    let selected = world.home.checkpoint(&request).unwrap();
    assert!(selected.generation() > 0);
    assert_eq!(observe(&world, &request, true), before);
    world.home.close(&request).unwrap().reclaim();

    let reopened = World::open(Some(&path), false);
    assert_eq!(observe(&reopened, &request, true), before);
}

#[test]
fn wal_only_crash_reopen_restores_global_and_branched_state_without_hidden_branches() {
    if let Some(path) = std::env::var_os(CHILD_PATH) {
        write_and_park(Path::new(&path));
    }
    let module = module_path!().split_once("::").unwrap().1;
    let test = format!("{module}::wal_only_crash_reopen_restores_global_and_branched_state_without_hidden_branches");
    let (path, ready) = kill_when_ready(&test, CHILD_PATH);
    let before: State = serde_json::from_slice(&fs::read(ready).unwrap()).unwrap();

    let lease = checkpoint_capture::lease(128 * 1024 * 1024);
    let request = ExecutionRequest::leased(&lease);
    let reopened = World::open(Some(&path), false);
    assert_eq!(observe(&reopened, &request, false), before);
}

/// Runs `test` in a child process with `env` naming its Home, waits until it
/// writes the ready file, then terminates it with the Home still open.
/// Returns the Home path and the ready file.
pub(super) fn kill_when_ready(test: &str, env: &str) -> (PathBuf, PathBuf) {
    let run = directory();
    fs::create_dir(&run).unwrap();
    let path = run.join("home");
    let ready = path.with_extension("ready");
    let output = path.with_extension("log");
    let transcript = fs::File::create(&output).unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env(env, &path)
        .stdout(transcript.try_clone().unwrap())
        .stderr(transcript)
        .spawn()
        .unwrap();
    let mut running = process_deadline::RunningChild {
        child: Some(child),
        bound: TERMINATION_BOUND,
    };
    wait_until_written(&mut running, &ready, &output);
    let child = running.child.as_mut().unwrap();
    child
        .kill()
        .expect("terminate the writer with its Home still open");
    let status = process_deadline::wait_for_exit(child, Instant::now() + TERMINATION_BOUND)
        .unwrap()
        .expect("reap the writer after OS termination");
    running.child.take();
    assert!(
        !status.success(),
        "the writer did not perform a clean shutdown"
    );
    (path, ready)
}

fn write_and_park(path: &Path) -> ! {
    let lease = checkpoint_capture::lease(128 * 1024 * 1024);
    let request = ExecutionRequest::leased(&lease);
    let world = World::open(Some(path), true);
    write_both(&world);
    let observed = observe(&world, &request, false);
    let pending = path.with_extension("pending");
    fs::write(&pending, serde_json::to_vec(&observed).unwrap()).unwrap();
    fs::rename(pending, path.with_extension("ready")).unwrap();
    loop {
        std::hint::black_box(&world);
        std::thread::park();
    }
}

fn wait_until_written(running: &mut process_deadline::RunningChild, ready: &Path, output: &Path) {
    let deadline = Instant::now() + process_deadline::DEFAULT_CHILD_PROCESS_HANG_GUARD;
    loop {
        if let Some(status) = running.child.as_mut().unwrap().try_wait().unwrap() {
            running.child.take();
            panic!(
                "writer exited before OS termination ({status})\n{}",
                fs::read_to_string(output).unwrap()
            );
        }
        if ready.is_file() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "writer never reached the WAL observation\n{}",
            fs::read_to_string(output).unwrap()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn write_both(world: &World) {
    world.assert_branches(&[PRIMARY]);
    let branch = world.cut_branch().branch();
    let owner = world.session(OWNER);
    let before = owner.global().snapshot().unwrap();
    assert_eq!(settings(&before), INITIAL);
    let writer = world.session(BRANCH_ONLY).on_branch(branch);
    assert!(!branch_has_grant(&writer));
    grant_on_branch(&writer);
    for (key, value) in KEYS.into_iter().zip(WRITTEN) {
        owner.global().run(set(&owner, key, value)).unwrap();
    }
}

fn observe(world: &World, request: &ExecutionRequest<'_, '_>, checkpointed: bool) -> State {
    world.assert_branches(&[BRANCH, PRIMARY]);
    let owner = world.session(OWNER);
    let branch = owner
        .branches()
        .branch(&BranchName::new(BRANCH).unwrap())
        .unwrap()
        .unwrap()
        .branch();
    let main = world.session(BRANCH_ONLY);
    let existing = world.session(BRANCH_ONLY).on_branch(branch);
    let snapshot = owner.global().snapshot().unwrap();
    let values = settings(&snapshot);
    let branch_grants = [branch_has_grant(&main), branch_has_grant(&existing)];
    assert_eq!(values, WRITTEN);
    assert_eq!(branch_grants, [false, true]);

    let inspected = world.home.inspect_checkpoint(request).unwrap();
    assert!(inspected.pending.is_none());
    let journal_heads = [
        "relational.canonical-commits",
        "global.relational.canonical-commits",
    ]
    .map(|name| {
        let journal = inspected
            .journals
            .iter()
            .find(|journal| journal.name == name)
            .unwrap();
        assert!(journal.head > 0, "{journal:?}");
        if checkpointed {
            assert_eq!(journal.covered, journal.head, "{journal:?}");
        } else {
            assert_eq!(journal.covered, 0, "{journal:?}");
        }
        journal.head
    });
    State {
        values,
        global_position: snapshot.rev().sequence().position(),
        branch_grants,
        journal_heads,
    }
}
