//! Background upkeep publishes the WAL-first committed backlog beside
//! commits: no commit refuses beside a publication, every acknowledged commit
//! survives an unclean drop, and writers that outrun a stalled drain publish
//! the backlog themselves at the hard bound, each within its own deadline.
use super::*;
use crate::query_journal::QueryJournalPublicationOutcome;
use worth_store::physical_runtime::production::PhysicalMutationCheckpoint;

const COMMITS: usize = 120;
/// Far more commits than the default backlog bounds hold.
const OUTRUN_LIMIT: usize = 400;
/// A publication's own deadline: far above an unblocked publication's latency.
const COMMIT_DEADLINE: std::time::Duration = std::time::Duration::from_millis(1_500);

/// Advances one query journal publication to its terminal outcome.
fn settle(
    journal: &crate::query_journal::ApplicationQueryJournal,
    request: &ExecutionRequest<'_, '_>,
    position: u64,
) -> QueryJournalPublicationOutcome {
    loop {
        match journal.advance(request, position, b"obligation") {
            QueryJournalPublicationOutcome::Pending => std::thread::yield_now(),
            outcome => return outcome,
        }
    }
}

fn serial_policy() -> worth_execution::SerialRequest {
    worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(16 << 20)),
        worth_execution::CancellationToken::new(),
        None,
    )
}

/// Stops and joins a helper thread however the test leaves, unwinding
/// included, so a failed assertion never strands a thread holding the Home.
struct Joined<'a, T> {
    stop: Box<dyn Fn() + 'a>,
    thread: Option<std::thread::JoinHandle<T>>,
}

impl<T> Joined<'_, T> {
    fn join(mut self) -> T {
        (self.stop)();
        let thread = self.thread.take().expect("joined once");
        thread.join().unwrap()
    }
}

impl<T> Drop for Joined<'_, T> {
    fn drop(&mut self) {
        (self.stop)();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[test]
fn upkeep_drains_a_soft_bound_backlog_when_no_checkpoint_is_due() {
    let directory = tempfile::tempdir().unwrap();
    let policy = serial_policy();
    let execution = ExecutionRequest::serial(&policy);
    let home = super::open_attached_home(&directory, &execution);
    // No checkpoint ever becomes due: only the backlog can wake upkeep.
    let never = std::num::NonZeroU64::MAX;
    let limits = crate::ApplicationHomeCheckpointLimits::new(never, never).with_wal_bytes(never);
    let operation = home.checkpoint_operation(limits).unwrap();
    operation.install_home_checkpoint_maintenance().unwrap();
    // The inspection retains the memo that proves later wakes not due.
    assert!(matches!(operation.after_advancement(&execution), Ok(None)));
    let serving = &home.home.context.serving;
    let mut committed = 0;
    while !serving.committed_backlog_drain_due() {
        assert!(
            committed < OUTRUN_LIMIT,
            "the backlog never reached the soft bound"
        );
        let key = format!("soft-{committed}");
        crate::tests::native_schema::commit(home.relational().runtime(), &execution, &key);
        committed += 1;
    }
    assert!(matches!(
        operation.automatic_checkpoint_maintenance(&execution),
        Ok(None)
    ));
    super::background_upkeep::eventually(|| serving.committed_backlog_bytes() == 0);
    // Joined upkeep ran no checkpoint: its drain alone published the backlog.
    operation.retire_checkpoint_maintenance().unwrap();
    assert_eq!(home.home.context.checkpoint.acknowledged_native()[0], 0);
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "category: coordinated storage-owner unit-test harness; purpose: commits beside concurrent backlog publication survive an unclean drop; source: worth-store-application::world_section::readmission::tests::committed_backlog_drain::commits_beside_concurrent_backlog_publication_survive_an_unclean_drop; lexical counts: std::thread::spawn=1, std::thread::scope=0, std::thread::Scope::spawn=0, available_parallelism=0; a stop flag and join bound the second publisher"
)]
fn commits_beside_concurrent_backlog_publication_survive_an_unclean_drop() {
    let directory = tempfile::tempdir().unwrap();
    let policy = serial_policy();
    let execution = ExecutionRequest::serial(&policy);
    let home = super::open_attached_home(&directory, &execution);
    // Every commit is due by count: checkpoints and reclaim run beside too.
    let limits = crate::ApplicationHomeCheckpointLimits::new(
        std::num::NonZeroU64::MIN,
        std::num::NonZeroU64::MAX,
    );
    let operation = home.checkpoint_operation(limits).unwrap();
    operation.install_home_checkpoint_maintenance().unwrap();
    // A second publisher beside upkeep keeps a publication in flight while
    // commits stage and install over the committed root.
    let serving = Arc::clone(&home.home.context.serving);
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let thread = std::thread::spawn({
        let stop = Arc::clone(&stop);
        move || {
            let mut published = 0_u32;
            while !stop.load(std::sync::atomic::Ordering::Acquire) {
                if serving.publish_committed_backlog().unwrap() {
                    published += 1;
                } else {
                    std::thread::yield_now();
                }
            }
            published
        }
    });
    let publisher = Joined {
        stop: Box::new(move || stop.store(true, std::sync::atomic::Ordering::Release)),
        thread: Some(thread),
    };
    for commit in 0..COMMITS {
        // `commit` unwraps: Busy, ScopeConflict or DurabilityUnresolved fail here.
        crate::tests::native_schema::commit(
            home.relational().runtime(),
            &execution,
            &format!("beside-drain-{commit}"),
        );
        operation
            .automatic_checkpoint_maintenance(&execution)
            .unwrap();
    }
    assert!(publisher.join() > 0, "no publication raced a commit");
    let acknowledged =
        crate::tests::native_schema::artifacts(&execution, home.relational().runtime());
    assert_eq!(acknowledged.len(), COMMITS);
    // No close capture: reopen recovers from the published root and the WAL.
    drop(operation);
    drop(home);
    let reopened = super::open_attached_home(&directory, &execution);
    assert_eq!(
        crate::tests::native_schema::artifacts(&execution, reopened.relational().runtime()),
        acknowledged
    );
}

#[test]
fn commits_outrunning_a_stalled_drain_publish_the_backlog_at_the_hard_bound() {
    let directory = tempfile::tempdir().unwrap();
    let policy = serial_policy();
    let execution = ExecutionRequest::serial(&policy);
    let home = super::open_attached_home(&directory, &execution);
    let operation = home
        .checkpoint_operation(crate::ApplicationHomeCheckpointLimits::default())
        .unwrap();
    // Upkeep holds the drain delegation but is never woken: the drain stalls.
    operation.install_home_checkpoint_maintenance().unwrap();
    let serving = &home.home.context.serving;
    let mut soft_crossed_at = None;
    let mut published_inline = false;
    for commit in 0..OUTRUN_LIMIT {
        let before = serving.committed_backlog_bytes();
        crate::tests::native_schema::commit(
            home.relational().runtime(),
            &execution,
            &format!("outrun-{commit}"),
        );
        let after = serving.committed_backlog_bytes();
        if let Some(crossed) = soft_crossed_at {
            if after < before {
                // Past the soft bound the delegated backlog grew before a
                // commit published it.
                assert!(commit > crossed + 1, "the soft bound published inline");
                published_inline = true;
                break;
            }
        } else if serving.committed_backlog_drain_due() {
            soft_crossed_at = Some(commit);
        }
    }
    assert!(
        soft_crossed_at.is_some(),
        "the backlog never reached the soft bound"
    );
    assert!(
        published_inline,
        "writers outran the drain without backpressure"
    );
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "category: coordinated storage-owner unit-test harness; purpose: a publication waiting out an in-flight drain stops at its deadline before effect; source: worth-store-application::world_section::readmission::tests::committed_backlog_drain::a_publication_waiting_out_an_in_flight_drain_stops_at_its_deadline_before_effect; lexical counts: std::thread::spawn=1, std::thread::scope=0, std::thread::Scope::spawn=0, available_parallelism=0; a pause gate and join bound the drain"
)]
fn a_publication_waiting_out_an_in_flight_drain_stops_at_its_deadline_before_effect() {
    let directory = tempfile::tempdir().unwrap();
    let policy = serial_policy();
    let execution = ExecutionRequest::serial(&policy);
    let home = super::open_attached_home(&directory, &execution);
    let operation = home
        .checkpoint_operation(crate::ApplicationHomeCheckpointLimits::default())
        .unwrap();
    operation.install_home_checkpoint_maintenance().unwrap();
    let serving = Arc::clone(&home.home.context.serving);
    let runtime = home.relational().runtime();
    let mut committed = 0;
    // Relational commits stop only at Store's own publication deadline.
    while !serving.committed_backlog_drain_due() {
        assert!(
            committed < OUTRUN_LIMIT,
            "the backlog never reached the soft bound"
        );
        crate::tests::native_schema::commit(runtime, &execution, &format!("before-{committed}"));
        committed += 1;
    }
    // The drain takes the backlog and stops in the middle of its writeback.
    let writeback = serving
        .pause_physical_mutation_at(PhysicalMutationCheckpoint::DuringCheckpointFrameWriteback);
    let drain = Joined {
        stop: Box::new(|| writeback.release()),
        thread: Some(std::thread::spawn({
            let serving = Arc::clone(&serving);
            move || serving.publish_committed_backlog()
        })),
    };
    assert!(writeback.await_arrival());
    // Query journal publications, which carry their request's deadline into
    // Store, continue until one reaches the hard bound and must wait.
    let journal = crate::query_journal::ApplicationQueryJournal::new(
        &serving,
        crate::QueryJournalStreamId::Obligations,
    );
    let clock = worth_execution::MonotonicClock::system();
    let mut position = 1;
    let stopped = loop {
        assert!(
            position < 2 * OUTRUN_LIMIT as u64,
            "no publication reached the hard bound"
        );
        let bounded = worth_execution::SerialRequest::from_memory(
            worth_execution::SerialMemoryBudget::new(Some(16 << 20)),
            worth_execution::CancellationToken::new(),
            Some(clock.deadline_at(clock.now() + COMMIT_DEADLINE)),
        );
        match settle(&journal, &ExecutionRequest::serial(&bounded), position) {
            QueryJournalPublicationOutcome::Committed { .. } => position += 1,
            outcome => break outcome,
        }
    };
    assert!(
        position > 1,
        "no publication committed beside the paused drain"
    );
    // It stopped at its own deadline before any effect: refused, not unresolved.
    assert!(
        matches!(
            stopped,
            QueryJournalPublicationOutcome::Refused(
                crate::query_journal::QueryJournalDenial::Execution(
                    worth_execution::WorkCeilingDenial::Stopped(
                        worth_execution::MapKernelStop::DeadlineElapsed
                    )
                )
            )
        ),
        "a waiting publication did not stop at its deadline: {stopped:?}"
    );
    assert!(drain.join().unwrap());
    // The stopped original's fate settles as proven no-effect, and the Home
    // commits again with every acknowledged commit kept.
    let settled = settle(&journal, &execution, position);
    assert!(
        matches!(settled, QueryJournalPublicationOutcome::ProvenNoEffect { position: original, .. } if original == position),
        "the stopped original did not settle as no-effect: {settled:?}"
    );
    crate::tests::native_schema::commit(runtime, &execution, "after-drain");
    assert_eq!(
        crate::tests::native_schema::artifacts(&execution, runtime).len(),
        committed + 1
    );
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "category: coordinated storage-owner unit-test harness; purpose: a commit that waited out a drain publishes only a backlog still due; source: worth-store-application::world_section::readmission::tests::committed_backlog_drain::a_commit_that_waited_out_a_drain_publishes_only_a_backlog_still_due; lexical counts: std::thread::spawn=0, std::thread::scope=1, std::thread::Scope::spawn=2, available_parallelism=0; a pause gate released on unwind and the scope join bound both threads"
)]
fn a_commit_that_waited_out_a_drain_publishes_only_a_backlog_still_due() {
    let directory = tempfile::tempdir().unwrap();
    let policy = serial_policy();
    let execution = ExecutionRequest::serial(&policy);
    let home = super::open_attached_home(&directory, &execution);
    let operation = home
        .checkpoint_operation(crate::ApplicationHomeCheckpointLimits::default())
        .unwrap();
    operation.install_home_checkpoint_maintenance().unwrap();
    let serving = &home.home.context.serving;
    let runtime = home.relational().runtime();
    let mut committed = 0;
    while !serving.committed_backlog_drain_due() {
        assert!(
            committed < OUTRUN_LIMIT,
            "the backlog never reached the soft bound"
        );
        crate::tests::native_schema::commit(runtime, &execution, &format!("before-{committed}"));
        committed += 1;
    }
    let writeback = serving
        .pause_physical_mutation_at(PhysicalMutationCheckpoint::DuringCheckpointFrameWriteback);
    let journal = crate::query_journal::ApplicationQueryJournal::new(
        serving,
        crate::QueryJournalStreamId::Obligations,
    );
    let mut position = 1;
    std::thread::scope(|scope| {
        let release = Joined::<()> {
            stop: Box::new(|| writeback.release()),
            thread: None,
        };
        let drain = scope.spawn(|| serving.publish_committed_backlog());
        assert!(writeback.await_arrival());
        // The paused drain's taken chain stays charged until it ends.
        let taken = serving.committed_backlog_bytes();
        let clock = worth_execution::MonotonicClock::system();
        loop {
            assert!(
                position < 2 * OUTRUN_LIMIT as u64,
                "no publication reached the hard bound"
            );
            let bounded = worth_execution::SerialRequest::from_memory(
                worth_execution::SerialMemoryBudget::new(Some(16 << 20)),
                worth_execution::CancellationToken::new(),
                Some(clock.deadline_at(clock.now() + COMMIT_DEADLINE)),
            );
            match settle(&journal, &ExecutionRequest::serial(&bounded), position) {
                QueryJournalPublicationOutcome::Committed { .. } => position += 1,
                _ => break,
            }
        }
        // At the hard bound, a commit with no deadline waits for the drain.
        let waiting = scope.spawn(|| {
            let policy = serial_policy();
            crate::tests::native_schema::commit(
                runtime,
                &ExecutionRequest::serial(&policy),
                "waited",
            );
        });
        std::thread::sleep(COMMIT_DEADLINE / 4);
        let residual = serving.committed_backlog_bytes() - taken;
        assert!(residual > 0, "nothing installed beside the paused drain");
        drop(release);
        assert!(drain.join().unwrap().unwrap());
        waiting.join().unwrap();
        // With the drain's chain published, what installed after its take is
        // below the bound: the waiting commit published none of it.
        assert!(
            serving.committed_backlog_bytes() > residual,
            "the waiting commit republished a backlog no longer due"
        );
    });
    let settled = settle(&journal, &execution, position);
    assert!(
        matches!(
            settled,
            QueryJournalPublicationOutcome::ProvenNoEffect { .. }
        ),
        "the stopped probe did not settle as no-effect: {settled:?}"
    );
    let acknowledged = crate::tests::native_schema::artifacts(&execution, runtime);
    assert_eq!(acknowledged.len(), committed + 1);
    drop(operation);
    drop(home);
    let reopened = super::open_attached_home(&directory, &execution);
    assert_eq!(
        crate::tests::native_schema::artifacts(&execution, reopened.relational().runtime()),
        acknowledged
    );
}
