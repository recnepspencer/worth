use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use worth_execution::{CancellationToken, SerialMemoryBudget, SerialRequest};
use worth_foundational::facade::PartitionId;

use super::*;
use crate::branch::owner_services::SignalOwnerCancellationSource;
use crate::data::temporal::ClockDomain;
use crate::logic::transaction::SignalRuntime;

fn runtime_with_channel(
    limit: usize,
) -> (
    SignalRuntime<(), (), (), (), ()>,
    InstalledSignalObservedChannel,
) {
    let mut graph = SignalGraph::new();
    let channel = InstalledSignalObservedChannel::install(
        &mut graph,
        NonZeroUsize::new(limit).unwrap(),
        TemporalDuration::temporal_duration(5).unwrap(),
    );
    (SignalRuntime::build_for::<()>(graph), channel)
}

fn serial() -> SerialRequest {
    SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(8 << 20)),
        CancellationToken::new(),
        None,
    )
}

fn key(slot: u64) -> EntityId {
    EntityId::new(PartitionId::new(0), slot, 0)
}

fn advance(tick: u64) -> ClockAdvanceRequest {
    ClockAdvanceRequest::new(ClockDomain::MonotonicExecution, ClockTick::new(tick))
}

#[test]
fn restoring_a_snapshot_releases_the_live_payload() {
    let (mut runtime, channel) = runtime_with_channel(1);
    let branch = runtime.current_branch();
    let initial = runtime.observe_signal_branch_basis(branch.clone()).unwrap();
    let (_, mutation, _) = runtime.owner_port_slots().unwrap();
    let owner = mutation.upgrade_owner().unwrap();
    let admission = owner.admit().unwrap();
    let cell = owner.lookup_cell(&admission, branch.id).unwrap();
    let cancellation = SignalOwnerCancellationSource::new().token();
    let funding = serial();
    let execution = ExecutionRequest::serial(&funding);
    mutation
        .publish_observed(&execution, &initial, &channel, key(1), 17_u64, &|| {
            Some(advance(0))
        })
        .unwrap()
        .unwrap();
    let payload = cell
        .with_state(&admission, |state, _| {
            let slot = state.observed_slot(&channel, key(1)).unwrap().unwrap();
            Arc::downgrade(&slot.payload)
        })
        .unwrap();
    let snapshot = mutation.capture_exact(&initial, &cancellation).unwrap();
    assert!(
        payload.upgrade().is_some(),
        "capture keeps the live payload"
    );
    mutation
        .restore_exact(
            snapshot.captured_basis(),
            snapshot.admitted_snapshot(),
            &cancellation,
        )
        .unwrap();
    assert!(
        payload.upgrade().is_none(),
        "restore discards the live payload"
    );
}

#[test]
fn queued_expiry_uses_the_clock_after_a_concurrent_publication() {
    let (mut runtime, channel) = runtime_with_channel(2);
    let branch = runtime.current_branch();
    let selected = runtime.observe_signal_branch_basis(branch.clone()).unwrap();
    let (basis, mutation, _) = runtime.owner_port_slots().unwrap();
    let owner = mutation.upgrade_owner().unwrap();
    let admission = owner.admit().unwrap();
    let cell = owner.lookup_cell(&admission, branch.id).unwrap();
    let funding = serial();
    let execution = ExecutionRequest::serial(&funding);
    mutation
        .publish_observed(&execution, &selected, &channel, key(1), 17_u64, &|| {
            Some(advance(0))
        })
        .unwrap()
        .unwrap();

    let tick = AtomicU64::new(5);
    let sample_clock = || Some(advance(tick.load(Ordering::SeqCst)));
    thread::scope(|threads| {
        let queued = cell
            .with_live_input_state(&admission, &selected, |state| {
                let waits = cell.cost_snapshot().waits();
                let queued = threads.spawn(|| {
                    let funding = serial();
                    mutation.take_observed_wake(
                        &ExecutionRequest::serial(&funding),
                        &selected,
                        &channel,
                        key(1),
                        &sample_clock,
                    )
                });
                let timeout = Instant::now() + Duration::from_secs(5);
                while cell.cost_snapshot().waits() == waits {
                    assert!(
                        Instant::now() < timeout,
                        "expiry did not contend on the live cell"
                    );
                    thread::yield_now();
                }
                tick.store(10, Ordering::SeqCst);
                state
                    .publish_observed(&execution, &channel, key(2), 23_u64, &sample_clock)
                    .unwrap()
                    .unwrap();
                queued
            })
            .unwrap();
        let wake = queued
            .join()
            .unwrap()
            .unwrap()
            .expect("the earlier key expired");
        assert_eq!(wake.due_tick(), ClockTick::new(5));
    });
    assert_eq!(
        basis
            .capture_observed(&selected, &channel, key(1))
            .unwrap()
            .copy_value(),
        Some(SignalObservedValue::Stale {
            last_value: 17_u64,
            expired_at: ClockTick::new(5)
        })
    );
}
