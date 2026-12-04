//! Allocator scaling of one environment fork from an installed Memory Home.
#[path = "scope_keyset.rs"]
mod scope_keyset;

use std::cell::RefCell;
use std::sync::{Arc, Once};

use tracking_allocator::{
    AllocationGroupId, AllocationGroupToken, AllocationRegistry, AllocationTracker,
};
use worth_query_host::facade::forks::ForkSpec;
use worth_query_host::facade::runtime::time::ControlledTime;

use crate::rebac_eligibility_dx::{program, roles::PublishDocument};
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;

#[global_allocator]
static ALLOCATOR: tracking_allocator::Allocator<std::alloc::System> =
    tracking_allocator::Allocator::system();
static INSTALL: Once = Once::new();

thread_local! {
    static SAMPLE: RefCell<Option<(AllocationGroupId, usize, usize)>> = const { RefCell::new(None) };
}

struct ForkAllocations;
impl AllocationTracker for ForkAllocations {
    fn allocated(&self, _: usize, size: usize, _: usize, group: AllocationGroupId) {
        let _ = SAMPLE.try_with(|sample| {
            if let Some((id, calls, bytes)) = sample.borrow_mut().as_mut()
                && group == *id
            {
                *calls += 1;
                *bytes += size;
            }
        });
    }

    fn deallocated(
        &self,
        _: usize,
        _: usize,
        _: usize,
        _: AllocationGroupId,
        _: AllocationGroupId,
    ) {
    }
}

/// What `body` allocates on this thread: calls and bytes.
pub(crate) fn measure(body: impl FnOnce()) -> (usize, usize) {
    INSTALL.call_once(|| {
        AllocationRegistry::set_global_tracker(ForkAllocations).unwrap();
        AllocationRegistry::enable_tracking();
    });
    let mut token = AllocationGroupToken::register().unwrap();
    let id = token.id();
    let group = token.enter();
    SAMPLE.with(|sample| *sample.borrow_mut() = Some((id, 0, 0)));
    body();
    let (_, calls, bytes) = SAMPLE.take().unwrap();
    drop(group);
    (calls, bytes)
}

fn fork_cost(records: usize, retired: usize) -> (usize, usize) {
    let clock = WorthQueryAdmissionClock::system();
    let time = Arc::new(ControlledTime::at_unix_secs(1_800_000_000));
    let home = program::open_at(None, &clock, &time);
    let principal = program::principal(&home, &clock, "admin");
    let admin = home.session(&principal);
    for row in 0..records {
        admin
            .run(PublishDocument {
                site: program::SITE.to_owned(),
                document: format!("scaling-{row:03}"),
            })
            .expect("publish an unrelated document");
    }
    let branches = admin.branches();
    let auth = worth_query_host::facade::forks::AuthContext::new(principal, &admin.fresh_scope());
    for _ in 0..retired {
        branches
            .fork_environment(ForkSpec::sandbox("retire"))
            .unwrap()
            .discard(&auth)
            .map_err(|(_, denial)| denial)
            .unwrap();
    }
    let spec = ForkSpec::sandbox("measured");
    let mut fork = None;
    let cost = measure(|| {
        fork = Some(branches.fork_environment(spec).unwrap());
    });
    fork.unwrap()
        .discard(&auth)
        .map_err(|(_, denial)| denial)
        .unwrap();
    cost
}

fn compare(axis: &str, small: (usize, usize), large: (usize, usize)) {
    assert!(small.0 > 0 && small.1 > 0);
    let calls = large.0 as f64 / small.0 as f64;
    let bytes = large.1 as f64 / small.1 as f64;
    println!(
        "{axis}: {} calls / {} B → {} calls / {} B, calls ×{calls:.6}, bytes ×{bytes:.6}",
        small.0, small.1, large.0, large.1
    );
    assert!(
        calls <= 1.1 && bytes <= 1.1,
        "fork allocation grows with {axis}"
    );
}

#[test]
fn fork_creation_allocations_are_flat_in_records_and_retired_forks() {
    compare(
        "records (10 → 100 new records)",
        fork_cost(10, 0),
        fork_cost(100, 0),
    );
    compare(
        "retired forks (64 → 640)",
        fork_cost(0, 64),
        fork_cost(0, 640),
    );
}
