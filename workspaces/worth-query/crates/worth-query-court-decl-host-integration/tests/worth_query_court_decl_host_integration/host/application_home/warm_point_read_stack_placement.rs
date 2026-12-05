//! Which stack a canonical point read runs on, observed from its allocations.
//! Optimized reads fit a 1 MiB main thread in place; a caller that is nearly
//! out of stack still moves the read to a fresh segment.
use super::pending_support::scope;
use super::warm_point_read_allocations::open_seeded;
use super::*;
use worth_query_testkit_host::facade::host::stack_placement::{
    measure_allocation_stack_span, stack_address,
};

const KIB: usize = 1024;

/// The default Windows main-thread stack.
fn on_one_mib_thread(body: impl FnOnce() + Send) {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(1024 * KIB)
            .spawn_scoped(scope, body)
            .expect("the 1 MiB thread starts")
            .join()
            .expect("the 1 MiB thread completes");
    });
}

fn remaining() -> usize {
    stacker::remaining_stack().expect("this target reports its stack limit")
}

/// Use real stack, 4 KiB at a time, until at most `left` bytes remain.
#[inline(never)]
fn descend_until<Output>(left: usize, at_depth: &mut dyn FnMut() -> Output) -> Output {
    let frame = std::hint::black_box([0_u8; 4 * KIB]);
    let output = if remaining() > left {
        descend_until(left, at_depth)
    } else {
        at_depth()
    };
    std::hint::black_box(&frame);
    output
}

/// Where one measured read ran, from the frame that started it.
#[derive(Debug)]
struct ReadPlacement {
    caller_remaining: usize,
    in_place: bool,
}

/// Opens a seeded Home on this thread, warms its point read, then measures
/// one more read entered with at most `left` bytes of this thread's stack.
fn warm_read_placement(left: usize) -> ReadPlacement {
    let lease = checkpoint_capture::lease(128 * 1024 * 1024);
    let home = open_seeded(10, 0, worth_execution::ExecutionRequest::leased(&lease));
    let runtime = home.runtime();
    let (_cancel, live) = scope();
    let principal = identity::inspection_authentication::authenticate(
        runtime.runtime().installed_schema(),
        &live,
    );
    let request = runtime.request(&principal, &live);
    let read = || {
        request
            .query(fixture::balance_query::AccountRead(
                "account-007".to_owned(),
            ))
            .execute()
            .expect("point read succeeds")
    };
    for _ in 0..2 {
        assert_eq!(read().rows(), &[7 * 7]);
    }
    descend_until(left, &mut || {
        let (frame, caller_remaining) = (stack_address(), remaining());
        let (result, span) = measure_allocation_stack_span(read);
        assert_eq!(result.rows(), &[7 * 7]);
        assert!(span.sampled_allocations > 0, "the read allocates: {span:?}");
        ReadPlacement {
            caller_remaining,
            in_place: span.within_caller_stack(frame, caller_remaining),
        }
    })
}

#[test]
fn warm_point_read_runs_in_place_on_a_one_mib_thread_in_optimized_builds() {
    on_one_mib_thread(|| {
        let placement = warm_read_placement(usize::MAX);
        assert!(
            placement.caller_remaining > 900 * KIB,
            "the read starts near the thread base: {placement:?}"
        );
        // Unoptimized frames keep the owner red zone, so only optimized reads fit.
        assert_eq!(
            placement.in_place,
            !cfg!(debug_assertions),
            "an optimized warm point read stays in place; an unoptimized one grows: {placement:?}"
        );
    });
}

#[test]
fn point_read_from_a_nearly_spent_stack_moves_to_a_fresh_segment() {
    on_one_mib_thread(|| {
        let placement = warm_read_placement(96 * KIB);
        assert!(placement.caller_remaining < 128 * KIB, "{placement:?}");
        assert!(
            !placement.in_place,
            "a read with too little stack left must grow: {placement:?}"
        );
    });
}
