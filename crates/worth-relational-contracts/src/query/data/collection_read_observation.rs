//! Read-only recorder at the native collection and revision-read boundaries.
use std::cell::Cell;

#[derive(Clone, Copy, Default)]
pub struct CollectionReadObservation {
    pub collection_plans: usize,
    pub related_plans: usize,
    pub projected_revisions: usize,
    pub detached_revisions_after_projection: usize,
}

thread_local! {
    static ACTIVE: Cell<Option<CollectionReadObservation>> = const { Cell::new(None) };
}

struct Restore(Option<CollectionReadObservation>);

impl Drop for Restore {
    fn drop(&mut self) {
        ACTIVE.set(self.0);
    }
}

/// Scoped to this thread and restores the original recorder during unwinding.
pub fn observe_collection_reads_for_test<T>(
    run: impl FnOnce() -> T,
) -> (T, CollectionReadObservation) {
    let _restore = Restore(ACTIVE.replace(Some(CollectionReadObservation::default())));
    let value = run();
    (value, ACTIVE.get().expect("active collection observation"))
}

pub fn record(update: impl FnOnce(&mut CollectionReadObservation)) {
    ACTIVE.with(|active| {
        if let Some(mut metrics) = active.get() {
            update(&mut metrics);
            active.set(Some(metrics));
        }
    });
}
