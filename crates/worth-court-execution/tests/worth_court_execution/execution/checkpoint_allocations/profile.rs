//! The per-call allocation and latency profile of a request's hot native
//! entries, top-level and nested, for serial and leased backing.
use super::counting::{over_calls, Allocations, CALLS};
use super::requests::{leased, serial, Backing, Policy, ACCOUNTED};
use std::time::Instant;
use worth_execution::ExecutionRequest;

/// One request entry the profile measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    Checkpoint,
    Reserve,
    Native,
    Consult,
}

pub(super) const ENTRIES: [Entry; 4] = [
    Entry::Checkpoint,
    Entry::Reserve,
    Entry::Native,
    Entry::Consult,
];

/// Where the measured entry runs relative to its request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Placement {
    TopLevel,
    /// Inside the request's declared single stage, which it joins.
    SingleStage,
    /// Inside a plain native scope of the request, below which it nests.
    NestedScope,
}

pub(super) const PLACEMENTS: [Placement; 3] = [
    Placement::TopLevel,
    Placement::SingleStage,
    Placement::NestedScope,
];

pub(super) fn call(request: ExecutionRequest<'_, '_>, entry: Entry) {
    match entry {
        Entry::Checkpoint => request
            .run_native_with_checkpoint(|context| context.poll())
            .unwrap()
            .0
            .unwrap(),
        Entry::Reserve => drop(request.reserve_retained_memory(64).unwrap()),
        Entry::Native => request.run_native(|_| ()).map(drop).unwrap(),
        Entry::Consult => request.consult().unwrap(),
    }
}

/// Runs `measure` at `placement` of `request`.
pub(super) fn placed<T>(
    request: ExecutionRequest<'_, '_>,
    placement: Placement,
    measure: impl FnOnce() -> T,
) -> T {
    match placement {
        Placement::TopLevel => measure(),
        Placement::SingleStage => request.run_single_stage(|_| measure()).unwrap().0,
        Placement::NestedScope => request.run_native_with_checkpoint(|_| measure()).unwrap().0,
    }
}

pub(super) fn allocations(
    request: ExecutionRequest<'_, '_>,
    placement: Placement,
    entry: Entry,
) -> Allocations {
    placed(request, placement, || over_calls(|| call(request, entry)))
}

fn nanos(request: ExecutionRequest<'_, '_>, placement: Placement, entry: Entry) -> f64 {
    // Latency is read from `--release`; a debug court only exercises the loop.
    const TIMED: u32 = if cfg!(debug_assertions) { 200 } else { 20_000 };
    placed(request, placement, || {
        for _ in 0..TIMED / 20 {
            call(request, entry);
        }
        let started = Instant::now();
        for _ in 0..TIMED {
            call(request, entry);
        }
        started.elapsed().as_nanos() as f64 / f64::from(TIMED)
    })
}

fn print_rows(label: &str, backing: &Backing<'_>) {
    let request = backing.request();
    for placement in PLACEMENTS {
        for entry in ENTRIES {
            let counted = allocations(request, placement, entry);
            println!(
                "| {label} | {placement:?} | {entry:?} | {:.2} | {:.1} | {:.1} |",
                counted.count as f64 / CALLS as f64,
                counted.bytes as f64 / CALLS as f64,
                nanos(request, placement, entry),
            );
        }
    }
}

/// Prints the profile table; run it directly in its isolated child process
/// with `--nocapture` to read the numbers.
#[test]
fn checkpoint_profile() {
    if crate::test_process::reexecute_isolated_test() {
        return;
    }
    println!("| backing | placement | entry | allocs/call | bytes/call | ns/call |");
    println!("|---|---|---|---|---|---|");
    print_rows("serial native", &serial(Policy::Native));
    print_rows("serial accounted", &serial(ACCOUNTED));
    print_rows("leased native", &leased(Policy::Native));
    print_rows("leased accounted", &leased(ACCOUNTED));
}
