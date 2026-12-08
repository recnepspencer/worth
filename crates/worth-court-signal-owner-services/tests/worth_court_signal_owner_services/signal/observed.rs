use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use worth_execution::{
    CancellationToken, ExecutionRequest, MonotonicClock, SerialMemoryBudget, SerialRequest,
};
use worth_foundational::facade::{EntityId, PartitionId};
use worth_signal::facade::durability::{InstalledSignalObservedChannel, SignalObservedValue};
use worth_signal::facade::{
    ClockAdvanceRequest, ClockDomain, ClockTick, SignalGraph, SignalRuntime, TemporalDuration,
};

mod programme;

pub(crate) fn runtime_with_channel(
    capacity: NonZeroUsize,
) -> (
    SignalRuntime<(), (), (), (), ()>,
    InstalledSignalObservedChannel,
) {
    let mut graph = SignalGraph::new();
    let channel = install_channel(&mut graph, capacity);
    (SignalRuntime::build_for::<()>(graph), channel)
}

fn install_channel(
    graph: &mut SignalGraph,
    capacity: NonZeroUsize,
) -> InstalledSignalObservedChannel {
    InstalledSignalObservedChannel::install(
        graph,
        capacity,
        TemporalDuration::temporal_duration(5).unwrap(),
    )
}

fn funding() -> SerialRequest {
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
fn queued_expiry_uses_the_clock_after_a_concurrent_publication() {
    let (mut runtime, channel) = runtime_with_channel(NonZeroUsize::new(2).unwrap());
    let selected = runtime
        .observe_signal_branch_basis(runtime.current_branch())
        .unwrap();
    let ports = runtime.owner_component_services().unwrap();
    let mutation = ports.mutation_port();
    let basis = ports.basis_port();
    let request = funding();
    let execution = ExecutionRequest::serial(&request);
    mutation
        .publish_observed(&execution, &selected, &channel, key(1), 17_u64, &|| {
            Some(advance(0))
        })
        .unwrap()
        .unwrap();

    let tick = AtomicU64::new(5);
    let sample_clock = || Some(advance(tick.load(Ordering::SeqCst)));
    let waits = || {
        basis
            .owner_service_cost_snapshot()
            .unwrap()
            .target_cell_waits()
    };
    let initial_waits = waits();
    let (lock_held, start_expiry) = mpsc::channel();
    let watchdog = MonotonicClock::system();
    thread::scope(|threads| {
        let (selected, channel, mutation) = (&selected, &channel, &mutation);
        let expiry = threads.spawn(move || {
            start_expiry.recv_timeout(Duration::from_secs(5)).unwrap();
            let request = funding();
            mutation.take_observed_wake(
                &ExecutionRequest::serial(&request),
                selected,
                channel,
                key(1),
                &sample_clock,
            )
        });
        mutation
            .publish_observed(&execution, selected, channel, key(2), 23_u64, &|| {
                lock_held.send(()).unwrap();
                let timeout = watchdog.now() + Duration::from_secs(5);
                while waits() == initial_waits {
                    assert!(
                        watchdog.now() < timeout,
                        "expiry did not contend on the live cell"
                    );
                    thread::yield_now();
                }
                tick.store(10, Ordering::SeqCst);
                sample_clock()
            })
            .unwrap()
            .unwrap();
        let wake = expiry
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
