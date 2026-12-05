//! Public physical-entry callback semantics, with no fabricated platform authority.
use crate::run_with_execution_stack;
use std::cell::Cell;
use std::rc::Rc;

#[test]
fn execution_stack_preserves_non_send_borrows_results_and_the_caller_thread() {
    let value = Rc::new(Cell::new(0));
    let caller = std::thread::current().id();
    let result: Result<Rc<Cell<i32>>, std::io::ErrorKind> = run_with_execution_stack(|| {
        assert_eq!(std::thread::current().id(), caller);
        value.set(7);
        Err(std::io::ErrorKind::Interrupted)
    });
    assert_eq!(result.unwrap_err(), std::io::ErrorKind::Interrupted);
    assert_eq!(value.get(), 7);
    let mut values = [1, 2];
    let borrowed = run_with_execution_stack(|| &mut values[..]);
    borrowed[0] = 3;
    assert_eq!(values, [3, 2]);
    let owned = run_with_execution_stack(|| Rc::clone(&value));
    assert!(Rc::ptr_eq(&owned, &value));
}

struct DropObservation(Rc<Cell<usize>>);
impl Drop for DropObservation {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn execution_stack_unwind_drops_the_original_callback_value_once() {
    let drops = Rc::new(Cell::new(0));
    let observed = DropObservation(Rc::clone(&drops));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_with_execution_stack::<()>(move || {
            let _observed = observed;
            panic!("original callback unwind");
        });
    }));
    assert!(result.is_err());
    assert_eq!(drops.get(), 1);
}

#[cfg(not(target_arch = "wasm32"))]
mod native_stack_growth {
    use super::run_with_execution_stack;
    use crate::execution_stack::{
        EXECUTION_STACK_RED_ZONE_BYTES, READ_EXECUTION_STACK_RED_ZONE_BYTES,
    };
    use crate::run_with_read_execution_stack;

    const KIB: usize = 1024;

    fn remaining() -> usize {
        stacker::remaining_stack().expect("this target reports its stack limit")
    }

    fn on_thread<Output: Send>(stack_bytes: usize, body: impl FnOnce() -> Output + Send) -> Output {
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .stack_size(stack_bytes)
                .spawn_scoped(scope, body)
                .expect("the test thread starts")
                .join()
                .expect("the test thread completes")
        })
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

    /// Remaining stack before the entry and inside its callback. A callback that
    /// ran on the caller's stack sees less; one on a fresh segment sees more.
    fn entry_and_callback_remaining() -> (usize, usize) {
        let entry = remaining();
        (entry, run_with_execution_stack(remaining))
    }

    #[test]
    fn execution_stack_runs_in_place_when_the_caller_holds_the_red_zone() {
        let (entry, inside) = on_thread(
            EXECUTION_STACK_RED_ZONE_BYTES + 256 * KIB,
            entry_and_callback_remaining,
        );
        assert!(
            entry >= EXECUTION_STACK_RED_ZONE_BYTES,
            "the fixture enters with the red zone: {entry}"
        );
        assert!(
            inside <= entry,
            "the callback ran on a fresh segment: {entry} -> {inside}"
        );
    }

    #[cfg(not(debug_assertions))]
    #[test]
    fn optimized_execution_stack_runs_in_place_on_a_default_two_mib_thread() {
        let (entry, inside) = on_thread(2 * 1024 * KIB, entry_and_callback_remaining);
        assert!(
            inside <= entry,
            "a default thread paid a segment: {entry} -> {inside}"
        );
    }

    #[test]
    fn execution_stack_grows_a_nearly_spent_caller_stack_once_for_nested_entries() {
        on_thread(1024 * KIB, || {
            let caller = std::thread::current().id();
            descend_until(128 * KIB, &mut || {
                let entry = remaining();
                assert!(
                    entry < 160 * KIB,
                    "the fixture leaves little stack: {entry}"
                );
                run_with_execution_stack(|| {
                    assert_eq!(std::thread::current().id(), caller);
                    let grown = remaining();
                    assert!(
                        grown >= EXECUTION_STACK_RED_ZONE_BYTES,
                        "grown segment: {grown}"
                    );
                    // Far more than the caller had left, so this overflows without growth.
                    let target = grown - EXECUTION_STACK_RED_ZONE_BYTES * 3 / 4;
                    let (nested_entry, nested_inside) =
                        descend_until(target, &mut entry_and_callback_remaining);
                    assert!(nested_inside <= nested_entry, "a nested entry grew again");
                });
            });
        });
    }

    fn read_entry_and_callback_remaining() -> (usize, usize) {
        let entry = remaining();
        (entry, run_with_read_execution_stack(remaining))
    }

    #[test]
    fn read_execution_stack_placement_on_a_one_mib_thread_follows_the_profile() {
        on_thread(1024 * KIB, || {
            let (entry, inside) = read_entry_and_callback_remaining();
            if cfg!(debug_assertions) {
                // Unoptimized reads keep the owner red zone, which no 1 MiB thread holds.
                assert!(inside > entry, "an unoptimized read stayed in place");
                return;
            }
            assert!(
                inside <= entry,
                "an optimized read paid a segment on a 1 MiB thread: {entry} -> {inside}"
            );
            // Owner work a read reaches still checks the owner red zone.
            let (owner_entry, owner_inside) =
                run_with_read_execution_stack(entry_and_callback_remaining);
            assert!(
                owner_inside > owner_entry,
                "an owner entry inside a read skipped its segment: {owner_entry} -> {owner_inside}"
            );
        });
    }

    #[test]
    fn read_execution_stack_grows_a_nearly_spent_caller() {
        on_thread(1024 * KIB, || {
            descend_until(96 * KIB, &mut || {
                let entry = remaining();
                assert!(
                    entry < 128 * KIB,
                    "the fixture leaves little stack: {entry}"
                );
                let grown = run_with_read_execution_stack(remaining);
                assert!(
                    grown
                        >= READ_EXECUTION_STACK_RED_ZONE_BYTES.max(EXECUTION_STACK_RED_ZONE_BYTES),
                    "a nearly spent read caller did not get a full segment: {grown}"
                );
            });
        });
    }
}
