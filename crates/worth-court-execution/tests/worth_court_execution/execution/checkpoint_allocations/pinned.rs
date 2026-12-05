//! A warm request's hot native entries allocate nothing per call: opening a
//! checkpoint scope, admitting retained memory, and consulting controls reuse
//! the thread's vacated cells, top-level or nested, serial or leased.
use super::counting::Allocations;
use super::profile::{allocations, ENTRIES, PLACEMENTS};
use super::requests::{leased, serial, Backing, Policy, ACCOUNTED};

const NOTHING: Allocations = Allocations { count: 0, bytes: 0 };

fn assert_allocation_free(label: &str, backing: &Backing<'_>) {
    let request = backing.request();
    for placement in PLACEMENTS {
        for entry in ENTRIES {
            assert_eq!(
                allocations(request, placement, entry),
                NOTHING,
                "{label} {placement:?} {entry:?} allocated per call"
            );
        }
    }
}

#[test]
fn warm_serial_entries_allocate_nothing_per_call() {
    assert_allocation_free("serial native", &serial(Policy::Native));
    assert_allocation_free("serial accounted", &serial(ACCOUNTED));
}

#[test]
fn warm_leased_entries_allocate_nothing_per_call() {
    if crate::test_process::reexecute_isolated_test() {
        return;
    }
    assert_allocation_free("leased native", &leased(Policy::Native));
    assert_allocation_free("leased accounted", &leased(ACCOUNTED));
}
