use std::sync::mpsc;
use std::time::Duration;

use worth_execution::{
    CancellationSource, ExecutionRequest, MapKernelStop, SerialMemoryBudget, SerialRequest,
    WorkCeilingDenial,
};
use worth_store::physical_runtime::production::PhysicalMutationCheckpoint;

use super::{with_backlog, Denial};

const CANCELLATION_LIMIT: Duration = Duration::from_millis(50);

#[test]
fn a_cancelled_writer_leaves_backpressure_while_writeback_is_stalled() {
    let directory = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    with_backlog(
        &directory.path().join("home"),
        &execution,
        32 << 10,
        |operation, serving| {
            let pause = serving.pause_physical_mutation_at(
                PhysicalMutationCheckpoint::DuringCheckpointFrameWriteback,
            );
            let cancellation = CancellationSource::new();
            let caller = SerialRequest::from_memory(
                SerialMemoryBudget::new(None),
                cancellation.token(),
                None,
            );
            let (send, receive) = mpsc::channel();
            std::thread::scope(|threads| {
                let foreground = threads.spawn(|| {
                    send.send(
                        operation
                            .automatic_checkpoint_maintenance(&ExecutionRequest::serial(&caller)),
                    )
                    .unwrap();
                });
                let arrived = pause.await_arrival();
                cancellation.cancel();
                let result = receive.recv_timeout(CANCELLATION_LIMIT);
                pause.release();
                foreground.join().unwrap();
                assert!(arrived, "the background worker never reached writeback");
                assert!(
                matches!(result, Ok(Err(Denial::Execution(WorkCeilingDenial::Stopped(MapKernelStop::Cancelled))))),
                "the foreground did not report cancellation within {CANCELLATION_LIMIT:?} while writeback was stalled: {result:?}",
            );
            });
        },
    );
}
