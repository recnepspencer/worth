//! A fuzzy Store checkpoint pre-drains the WAL-first committed backlog beside
//! commits before it fences installs: a commit arriving while the checkpoint
//! writes the backlog installs and is acknowledged at once, and only what it
//! installed is published under the fence. `Slice::RepackCheckpoint` runs
//! this checkpoint without the Home journal writer, as the commit here holds
//! it throughout.
use super::*;
use worth_store::physical_runtime::production::{
    PhysicalMutationCheckpoint, PhysicalMutationPauseGate,
};

/// Commits waiting in the backlog when the checkpoint starts.
const BACKLOG: usize = 8;
/// Far above an unblocked commit's latency, far below any test timeout.
const BESIDE_COMMIT_BOUND: std::time::Duration = std::time::Duration::from_secs(5);

fn serial_policy() -> worth_execution::SerialRequest {
    worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(16 << 20)),
        worth_execution::CancellationToken::new(),
        None,
    )
}

/// Releases the paused writeback however the scope leaves, unwinding
/// included, so a failed assertion never strands the joined threads.
struct ReleaseOnDrop<'a>(&'a PhysicalMutationPauseGate);

impl Drop for ReleaseOnDrop<'_> {
    fn drop(&mut self) {
        self.0.release();
    }
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "category: coordinated storage-owner unit-test harness; purpose: a commit installs beside a checkpoint's paused backlog writeback; source: worth-store-application::world_section::readmission::tests::checkpoint_predrain::a_commit_installs_beside_a_checkpoint_writing_the_backlog; lexical counts: std::thread::spawn=0, std::thread::scope=1, std::thread::Scope::spawn=2, available_parallelism=0; a pause gate released on unwind and the scope join bound both threads"
)]
fn a_commit_installs_beside_a_checkpoint_writing_the_backlog() {
    let directory = tempfile::tempdir().unwrap();
    let policy = serial_policy();
    let execution = ExecutionRequest::serial(&policy);
    let home = super::open_attached_home(&directory, &execution);
    let runtime = home.relational().runtime();
    let serving = &home.home.context.serving;
    for commit in 0..BACKLOG {
        crate::tests::native_schema::commit(runtime, &execution, &format!("backlog-{commit}"));
    }
    assert!(
        serving.committed_backlog_bytes() > 0,
        "the commits left no backlog"
    );
    let writeback = serving
        .pause_physical_mutation_at(PhysicalMutationCheckpoint::DuringCheckpointFrameWriteback);
    let (installed, beside_installed) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let release = ReleaseOnDrop(&writeback);
        let checkpoint = scope.spawn(|| {
            let policy = serial_policy();
            serving.complete_sealed_repack_checkpoint_within_request(&ExecutionRequest::serial(
                &policy,
            ))
        });
        assert!(
            writeback.await_arrival(),
            "the checkpoint never wrote the backlog"
        );
        let beside = scope.spawn(move || {
            let policy = serial_policy();
            let execution = ExecutionRequest::serial(&policy);
            crate::tests::native_schema::commit(runtime, &execution, "beside");
            let _ = installed.send(());
        });
        assert!(
            beside_installed.recv_timeout(BESIDE_COMMIT_BOUND).is_ok(),
            "a commit waited out the checkpoint's backlog writeback"
        );
        drop(release);
        assert!(matches!(checkpoint.join().unwrap(), Ok(true)));
        beside.join().unwrap();
    });
    // The beside commit installed before the fence, so the checkpoint
    // published it too: nothing is left unpublished.
    assert_eq!(serving.committed_backlog_bytes(), 0);
    let acknowledged = crate::tests::native_schema::artifacts(&execution, runtime);
    assert_eq!(acknowledged.len(), BACKLOG + 1);
    drop(home);
    let reopened = super::open_attached_home(&directory, &execution);
    assert_eq!(
        crate::tests::native_schema::artifacts(&execution, reopened.relational().runtime()),
        acknowledged
    );
}
