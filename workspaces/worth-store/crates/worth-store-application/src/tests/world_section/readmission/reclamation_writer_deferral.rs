//! Checkpoint reclamation takes the Home journal writer for each slice's root
//! step and defers to the next checkpoint when the writer stays busy past its
//! request. A repack slice selects and covers its generation without the
//! writer, so commits install beside that work, and the held repack refuses,
//! keeping every record, a generation the root no longer routes.
use super::*;
use worth_store::physical_runtime::production::{
    PhysicalMutationCheckpoint, PhysicalMutationPauseGate,
};
use worth_store::physical_runtime::{
    AnchoredRecordName, AnchoredRecordPublication, PhysicalMutationDeadline,
    PhysicalSealedRepackSelection as Selection, ServingPhysicalRuntime,
};

/// How long the reclaiming request lives while the writer stays held.
const REQUEST_LIFETIME: std::time::Duration = std::time::Duration::from_millis(200);
/// Native commits made before the sparse history.
const SPARSE_COMMITS: usize = 2;
/// An inline anchored value two of which never share a page.
const HALF_PAGE_VALUE: usize = 7_800;
/// Anchors whose first value stays current and anchors rewritten each round.
const KEPT: u8 = 3;
const CHURNED: u8 = 3;
const ROUNDS: u64 = 6;
const READ_LIMIT: u64 = 8 << 20;
/// Commits waiting in the backlog when reclamation starts.
const BACKLOG: usize = 8;
/// Far above an unblocked commit's latency, far below any test timeout.
const BESIDE_COMMIT_BOUND: std::time::Duration = std::time::Duration::from_secs(5);

fn serial_policy(bytes: u64) -> worth_execution::SerialRequest {
    worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(bytes)),
        worth_execution::CancellationToken::new(),
        None,
    )
}

fn anchor(kind: &str, index: u8) -> AnchoredRecordName {
    AnchoredRecordName::new(&format!("repack.{kind}-{index}")).unwrap()
}

fn anchors() -> impl Iterator<Item = AnchoredRecordName> {
    (0..KEPT)
        .map(|index| anchor("kept", index))
        .chain((0..CHURNED).map(|index| anchor("churned", index)))
}

/// Publishes the anchored value `(seed, generation)` over `generation`.
fn publish(serving: &ServingPhysicalRuntime, kind: &str, index: u8, generation: u64, seed: u8) {
    let value = (0..HALF_PAGE_VALUE)
        .map(|byte| seed ^ (generation as u8).wrapping_mul(37) ^ (byte as u8).rotate_left(3))
        .collect();
    let deadline = PhysicalMutationDeadline::after_milliseconds(30_000).unwrap();
    serving
        .anchored_records()
        .expect("anchored record access")
        .publish(AnchoredRecordPublication::new(
            anchor(kind, index),
            generation,
            value,
            crate::open::physical_admission::placement(),
            deadline,
        ))
        .unwrap();
}

/// Every anchor's current bytes, read through the serving root.
fn anchored_values(serving: &ServingPhysicalRuntime) -> Vec<Vec<u8>> {
    let records = serving.anchored_records().expect("anchored record access");
    anchors()
        .map(|name| {
            records
                .read(name, READ_LIMIT)
                .unwrap()
                .unwrap()
                .into_bytes()
        })
        .collect()
}

/// A Home with sealed generations sparse enough to repack, and no maintenance
/// checkpoint completed, so the first repack covers its generation with one.
/// The kept values interleave with churned ones; each round publishes and
/// seals its pages, and later rounds release every churned value but the last.
fn sparse_home(
    directory: &tempfile::TempDir,
    execution: &ExecutionRequest<'_, '_>,
) -> WorldReadmittedApplicationHome<(), (), (), (), ()> {
    let home = super::open_attached_home(directory, execution);
    for step in 0..SPARSE_COMMITS {
        let key = format!("sparse-{step}");
        crate::tests::native_schema::commit(home.relational().runtime(), execution, &key);
    }
    let serving = &home.home.context.serving;
    for round in 0..ROUNDS {
        for index in 0..KEPT.max(CHURNED) {
            if round == 0 && index < KEPT {
                publish(serving, "kept", index, 0, index);
            }
            if index < CHURNED {
                publish(serving, "churned", index, round, 100 + index);
            }
        }
        serving.publish_committed_backlog().unwrap();
    }
    home
}

/// Every acknowledged commit and anchored value, then the same after an
/// unclean drop and reopen.
fn assert_reopen_keeps(
    home: WorldReadmittedApplicationHome<(), (), (), (), ()>,
    directory: &tempfile::TempDir,
    execution: &ExecutionRequest<'_, '_>,
    commits: usize,
) {
    let acknowledged =
        crate::tests::native_schema::artifacts(execution, home.relational().runtime());
    assert_eq!(acknowledged.len(), commits);
    let values = anchored_values(&home.home.context.serving);
    drop(home);
    let reopened = super::open_attached_home(directory, execution);
    assert_eq!(
        crate::tests::native_schema::artifacts(execution, reopened.relational().runtime()),
        acknowledged
    );
    assert_eq!(anchored_values(&reopened.home.context.serving), values);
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
fn reclamation_waits_for_a_busy_writer_then_defers_when_its_request_expires() {
    let directory = tempfile::tempdir().unwrap();
    let policy = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(16 << 20)),
        worth_execution::CancellationToken::new(),
        None,
    );
    let execution = ExecutionRequest::serial(&policy);
    let home = super::open_attached_home(&directory, &execution);
    crate::tests::native_schema::commit(home.relational().runtime(), &execution, "busy-writer");
    let serving = &home.home.context.serving;
    let clock = worth_execution::MonotonicClock::system();
    let writer_deadline =
        worth_store::physical_runtime::PhysicalMutationDeadline::after_milliseconds(60_000)
            .unwrap();

    let (reclaimed, waited) = serving
        .excluding_home_journal_writers(writer_deadline, None, || {
            // The writer is held here, so reclamation's first slice waits.
            let expiring = worth_execution::SerialRequest::from_memory(
                worth_execution::SerialMemoryBudget::new(Some(16 << 20)),
                worth_execution::CancellationToken::new(),
                Some(clock.deadline_at(clock.now() + REQUEST_LIFETIME)),
            );
            let started = clock.now();
            let reclaimed = crate::checkpoint::reclaim::after_checkpoint(
                serving,
                &ExecutionRequest::serial(&expiring),
            );
            (reclaimed, clock.now() - started)
        })
        .expect("nothing else holds the writer");

    assert!(reclaimed.is_ok(), "a busy writer defers: {reclaimed:?}");
    // Deferral came from the expiry interrupting the writer wait, not from
    // a request already stopped before the first slice.
    assert!(waited >= REQUEST_LIFETIME / 2, "returned after {waited:?}");
}

#[test]
fn sliced_repack_keeps_round_ceiling_and_reaches_idle_without_self_chasing() {
    use worth_store::physical_runtime::PhysicalSealedPageRepackPassEnd as RepackEnd;
    let directory = tempfile::tempdir().unwrap();
    let policy = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(32 << 20)),
        worth_execution::CancellationToken::new(),
        None,
    );
    let execution = ExecutionRequest::serial(&policy);
    let home = super::open_attached_home(&directory, &execution);
    let runtime = home.relational().runtime();
    for step in 0..8 {
        crate::tests::native_schema::commit(runtime, &execution, &format!("repack-{step}"));
        home.checkpoint(&execution).unwrap();
    }
    let serving = &home.home.context.serving;
    let placement = crate::open::physical_admission::placement();
    let ceiling = serving.sealed_repack_ceiling();
    let mut slices = 0u64;
    let mut ended = RepackEnd::BudgetExhausted;
    while slices < 16 {
        let pass = serving
            .repack_sealed_pages_within_request_below(&execution, placement, 1, ceiling)
            .expect("sliced repack succeeds");
        slices += 1;
        ended = pass.end;
        if pass.end != RepackEnd::BudgetExhausted || pass.repacked_generations == 0 {
            break;
        }
    }
    assert_eq!(
        ended,
        RepackEnd::Idle,
        "fixed round ceiling must reach Idle instead of chasing fresh outputs across {slices} slices"
    );
    assert!(slices < 16, "must not burn all 16 repack slices: {slices}");
}

#[test]
fn sliced_reclaim_drains_over_thirty_two_collapsed_wal_commits_in_one_checkpoint() {
    use worth_store::physical_runtime::{PhysicalReclaimBudget, PhysicalReclaimPassEnd as End};
    let directory = tempfile::tempdir().unwrap();
    let policy = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(64 << 20)),
        worth_execution::CancellationToken::new(),
        None,
    );
    let execution = ExecutionRequest::serial(&policy);
    let home = super::open_attached_home(&directory, &execution);
    let runtime = home.relational().runtime();
    // More than 4 * 8 = 32 WAL-first commits collapsed by one checkpoint.
    for step in 0..48 {
        crate::tests::native_schema::commit(runtime, &execution, &format!("wal-collapse-{step}"));
    }
    home.checkpoint(&execution).unwrap();
    let serving = &home.home.context.serving;
    let residual = serving
        .reclaim_within_request(&execution, PhysicalReclaimBudget::new(8, 64 << 20))
        .expect("probe after checkpoint succeeds");
    assert_eq!(
        residual.discovered_superseded, 0,
        "sliced reclamation must drain all >32 collapsed entries in one checkpoint, left residual {residual:?}"
    );
    assert_ne!(
        residual.end,
        End::BudgetExhausted,
        "no discovery backlog may remain after one checkpoint: {residual:?}"
    );
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "category: coordinated storage-owner unit-test harness; purpose: a commit installs while a repack slice covers its generation; source: worth-store-application::world_section::readmission::tests::reclamation_writer_deferral::a_commit_installs_while_a_repack_slice_covers_its_generation; lexical counts: std::thread::spawn=0, std::thread::scope=1, std::thread::Scope::spawn=2, available_parallelism=0; a pause gate released on unwind and the scope join bound both threads"
)]
fn a_commit_installs_while_a_repack_slice_covers_its_generation() {
    let directory = tempfile::tempdir().unwrap();
    let policy = serial_policy(32 << 20);
    let execution = ExecutionRequest::serial(&policy);
    let home = sparse_home(&directory, &execution);
    let runtime = home.relational().runtime();
    let serving = &home.home.context.serving;
    for commit in 0..BACKLOG {
        crate::tests::native_schema::commit(runtime, &execution, &format!("backlog-{commit}"));
    }
    // This runtime has completed no maintenance checkpoint, so the first
    // repack slice's selection covers its generation with one; that
    // checkpoint's first write is the backlog the commits above left.
    let writeback = serving
        .pause_physical_mutation_at(PhysicalMutationCheckpoint::DuringCheckpointFrameWriteback);
    let (installed, beside_installed) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let release = ReleaseOnDrop(&writeback);
        let reclaim = scope.spawn(|| {
            let policy = serial_policy(32 << 20);
            crate::checkpoint::reclaim::after_checkpoint(
                serving,
                &ExecutionRequest::serial(&policy),
            )
        });
        assert!(
            writeback.await_arrival(),
            "the repack slice never covered its generation"
        );
        let beside = scope.spawn(move || {
            let policy = serial_policy(16 << 20);
            let execution = ExecutionRequest::serial(&policy);
            crate::tests::native_schema::commit(runtime, &execution, "beside");
            let _ = installed.send(());
        });
        assert!(
            beside_installed.recv_timeout(BESIDE_COMMIT_BOUND).is_ok(),
            "a commit waited out the repack slice's covering checkpoint"
        );
        drop(release);
        let reclaimed = reclaim.join().unwrap();
        assert!(reclaimed.is_ok(), "reclamation failed: {reclaimed:?}");
        beside.join().unwrap();
    });
    // Recovery over the repacked layout reproduces every acknowledged commit.
    assert_reopen_keeps(home, &directory, &execution, SPARSE_COMMITS + BACKLOG + 1);
}

#[test]
fn a_selected_generation_repacked_before_its_hold_refuses_and_keeps_every_record() {
    use worth_store::physical_runtime::PhysicalSealedPageRepackPassEnd as RepackEnd;
    let directory = tempfile::tempdir().unwrap();
    let policy = serial_policy(32 << 20);
    let execution = ExecutionRequest::serial(&policy);
    let home = sparse_home(&directory, &execution);
    let serving = &home.home.context.serving;
    let placement = crate::open::physical_admission::placement();
    let ceiling = serving.sealed_repack_ceiling();
    let Ok(Selection::Selected(candidate)) =
        serving.select_sealed_repack_within_request(&execution, ceiling)
    else {
        panic!("no sparse sealed generation to select");
    };
    // A whole pass wraps around to the selected generation and vacates it
    // before the selected repack takes its hold.
    let pass = serving
        .repack_sealed_pages_within_request_below(&execution, placement, 64, ceiling)
        .expect("the competing pass succeeds");
    assert!(pass.repacked_generations > 0, "nothing competed: {pass:?}");
    let stale = serving
        .repack_selected_within_request(&execution, placement, candidate)
        .expect("a refusal is an answer, not a stop");
    assert_eq!(stale.repacked_generations, 0);
    assert_eq!(stale.end, RepackEnd::Refused);
    assert_reopen_keeps(home, &directory, &execution, SPARSE_COMMITS);
}

#[test]
fn a_stopped_request_neither_selects_nor_repacks_and_moves_no_record() {
    let directory = tempfile::tempdir().unwrap();
    let policy = serial_policy(32 << 20);
    let execution = ExecutionRequest::serial(&policy);
    let home = sparse_home(&directory, &execution);
    let serving = &home.home.context.serving;
    let placement = crate::open::physical_admission::placement();
    let ceiling = serving.sealed_repack_ceiling();
    let cancellation = worth_execution::CancellationSource::new();
    let stopped = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(32 << 20)),
        cancellation.token(),
        None,
    );
    let stopped = ExecutionRequest::serial(&stopped);
    let Ok(Selection::Selected(candidate)) =
        serving.select_sealed_repack_within_request(&stopped, ceiling)
    else {
        panic!("no sparse sealed generation to select");
    };
    cancellation.cancel();
    assert!(matches!(
        serving.select_sealed_repack_within_request(&stopped, ceiling),
        Err(worth_execution::WorkCeilingDenial::Stopped(_))
    ));
    let Err((pass, worth_execution::WorkCeilingDenial::Stopped(_))) =
        serving.repack_selected_within_request(&stopped, placement, candidate)
    else {
        panic!("a stopped request repacked its selection");
    };
    assert_eq!(pass.repacked_generations, 0);
    // The whole loop under the stopped request takes no hold and does nothing.
    assert!(crate::checkpoint::reclaim::after_checkpoint(serving, &stopped).is_ok());
    assert_reopen_keeps(home, &directory, &execution, SPARSE_COMMITS);
}
