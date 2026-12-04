//! Checkpoint reclamation takes the Home journal writer for each slice and
//! defers to the next checkpoint when the writer stays busy past its request.
use super::*;

/// How long the reclaiming request lives while the writer stays held.
const REQUEST_LIFETIME: std::time::Duration = std::time::Duration::from_millis(200);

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
