//! Receiver-owned interleavings and read-only caller-pass observations.

use std::cell::RefCell;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
thread_local! {
    static PUBLICATIONS: RefCell<std::collections::BTreeMap<(u64, worth_relational::facade::identity::EntityId), u64>> = const { RefCell::new(std::collections::BTreeMap::new()) };
    static PUBLICATION_RECORDS: RefCell<std::collections::BTreeMap<(u64, worth_relational::facade::identity::EntityId), u64>> = const { RefCell::new(std::collections::BTreeMap::new()) };
}

pub fn observe_publication(
    published: bool,
    recorded: bool,
    runtime: u64,
    root: worth_relational::facade::identity::EntityId,
) {
    // Read-only recording is inert without the owned observer.
    if worth_query_execution_lineage::facade::domain_computation::execution_observation::is_installed() {
        if CLEANUP_REGISTERED.with(|registered| !registered.replace(true)) {
            worth_query_execution_lineage::facade::domain_computation::execution_observation::register_cleanup(clear_observations);
        }
        if published {
            PUBLICATIONS.with(|publications| {
                *publications
                    .borrow_mut()
                    .entry((runtime, root))
                    .or_default() += 1;
            });
        }
        if published && recorded {
            PUBLICATION_RECORDS.with(|records| {
                *records.borrow_mut().entry((runtime, root)).or_default() += 1;
            });
        }
    }
}

thread_local! { static CLEANUP_REGISTERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
fn clear_observations() {
    CLEANUP_REGISTERED.with(|registered| registered.set(false));
    PUBLICATIONS.with(|records| *records.borrow_mut() = Default::default());
    PUBLICATION_RECORDS.with(|records| *records.borrow_mut() = Default::default());
}

mod coordination;
