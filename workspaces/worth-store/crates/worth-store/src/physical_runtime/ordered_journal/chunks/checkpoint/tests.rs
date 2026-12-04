use super::{reclaim, CheckpointProgress, Failure};
use std::cell::Cell;
use worth_execution::MapKernelStop;

#[test]
fn active_capture_can_reclaim_before_the_next_chunk() {
    let due = Cell::new(true);
    reclaim(
        || due.get(),
        || Ok(()),
        || Ok(CheckpointProgress::Active),
        || {
            due.set(false);
            Ok(())
        },
    )
    .expect("the already active capture relieves pressure during the backoff");
}

#[test]
fn completed_capture_can_find_pressure_already_relieved() {
    let due = Cell::new(true);
    reclaim(
        || due.get(),
        || Ok(()),
        || {
            due.set(false);
            Ok(CheckpointProgress::Completed { reclaimed: false })
        },
        || panic!("terminal success does not wait again"),
    )
    .expect("a completed capture with no remaining pressure permits the append");
}

#[test]
fn cancelled_capture_preserves_the_original_request_stop() {
    let stopped = Cell::new(false);
    let result = reclaim(
        || true,
        || {
            if stopped.get() {
                Err(Failure::OriginalRequestStopped(MapKernelStop::Cancelled))
            } else {
                Ok(())
            }
        },
        || {
            stopped.set(true);
            Ok(CheckpointProgress::ProvenNoEffect)
        },
        || panic!("a stopped request does not retry"),
    );
    assert!(matches!(
        result,
        Err(Failure::OriginalRequestStopped(MapKernelStop::Cancelled))
    ));
}
