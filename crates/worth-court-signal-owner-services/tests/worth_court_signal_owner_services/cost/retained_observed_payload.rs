use std::num::NonZeroUsize;

use stats_alloc::{Region, INSTRUMENTED_SYSTEM};
use worth_execution::{CancellationToken, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_foundational::facade::{EntityId, PartitionId};
use worth_signal::facade::branch::SignalOwnerCancellationSource;
use worth_signal::facade::{ClockAdvanceRequest, ClockDomain, ClockTick};

use crate::signal::observed::runtime_with_channel;

#[test]
fn restoring_a_snapshot_releases_the_live_payload() {
    if crate::test_process::reexecute_isolated_test() {
        return;
    }
    const LARGE_PAYLOAD: usize = 64 * 1024;
    let (small_captured, small_restored) = retained_payload::<8>();
    let (large_captured, large_restored) = retained_payload::<LARGE_PAYLOAD>();
    let payload_scale = LARGE_PAYLOAD as i64;
    assert!(
        large_captured - small_captured > payload_scale / 2,
        "snapshot capture keeps the live payload"
    );
    assert!(
        (large_restored - small_restored).abs() < payload_scale / 2,
        "snapshot restore releases the live payload"
    );
}

fn retained_payload<const SIZE: usize>() -> (i64, i64) {
    let (mut runtime, channel) = runtime_with_channel(NonZeroUsize::MIN);
    let selected = runtime
        .observe_signal_branch_basis(runtime.current_branch())
        .unwrap();
    let mutation = runtime.owner_component_services().unwrap().mutation_port();
    let request = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(8 << 20)),
        CancellationToken::new(),
        None,
    );
    let execution = ExecutionRequest::serial(&request);
    let cancel = SignalOwnerCancellationSource::new().token();
    let region = Region::new(&INSTRUMENTED_SYSTEM);
    let retained = || {
        let stats = region.change();
        stats.bytes_allocated as i64 - stats.bytes_deallocated as i64
    };
    mutation
        .publish_observed(
            &execution,
            &selected,
            &channel,
            EntityId::new(PartitionId::new(0), 1, 0),
            [17_u8; SIZE],
            &|| {
                Some(ClockAdvanceRequest::new(
                    ClockDomain::MonotonicExecution,
                    ClockTick::new(0),
                ))
            },
        )
        .unwrap()
        .unwrap();
    let (snapshot, captured) = mutation
        .capture_exact(&selected, &cancel)
        .unwrap()
        .into_parts();
    let after_capture = retained();
    let _restored = mutation
        .restore_exact(&captured, &snapshot, &cancel)
        .unwrap();
    (after_capture, retained())
}
