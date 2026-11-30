//! Memory and Directory Homes expose the same frontier pin custody: pin,
//! list, read and expire follow one lease law on both media.
use std::num::NonZeroUsize;

use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::historical_cursor::{
    CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest,
};
use worth_query_host::facade::storage::{LeaseState, NestedDropPolicy, PinScope, PinSpec};

use super::super::courts::temp_home_path;
use super::support::{open, retire, DaymarkHome};

fn pin_and_expire(home: &DaymarkHome) {
    let funding = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(64 << 20)),
        CancellationSource::new().token(),
        None,
    );
    let request = ExecutionRequest::serial(&funding);
    let pins = home
        .storage()
        .frontier_pins()
        .expect("every Home installs frontier retention");
    let spec = |parent_pin| PinSpec {
        scope: PinScope::new(7),
        parent_pin,
        nested_drop_policy: NestedDropPolicy::RefuseIfPinnedByChild,
    };
    let (parent, manifest) = pins.pin(&request, spec(None)).expect("the frontier pins");
    let (child, _) = pins
        .pin(&request, spec(Some(parent)))
        .expect("a nested pin admits");
    let page = pins.list(&request, None, NonZeroUsize::MIN).unwrap();
    assert_eq!(page.pins(), &[parent]);
    assert_eq!(page.next_after(), Some(parent));
    assert_eq!(pins.read(&request, parent).unwrap(), manifest);

    assert!(
        pins.expire(&request, parent).is_err(),
        "a parent pinned by a child refuses to expire"
    );
    assert_eq!(
        pins.expire(&request, child).unwrap().state(),
        LeaseState::Expired
    );
    assert_eq!(
        pins.expire(&request, parent).unwrap().state(),
        LeaseState::Expired
    );
    assert!(
        pins.read(&request, parent).is_err(),
        "an expired pin fences readers"
    );
    let remaining = pins.list(&request, None, NonZeroUsize::MAX).unwrap();
    assert!(
        remaining.pins().is_empty(),
        "the drained parent releases its roots"
    );
}

#[test]
fn memory_and_directory_homes_share_one_frontier_pin_law() {
    let clock = WorthQueryAdmissionClock::system();
    let memory = open(None, &clock);
    pin_and_expire(&memory);
    drop(memory);

    let path = temp_home_path("workspace-frontier-pins");
    let directory = open(Some(&path), &clock);
    pin_and_expire(&directory);
    retire(directory);
    std::fs::remove_dir_all(path).unwrap();
}
