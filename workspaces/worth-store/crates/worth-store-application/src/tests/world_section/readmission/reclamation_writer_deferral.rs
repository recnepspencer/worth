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
