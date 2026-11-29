//! Read-only view issuance recorder, scoped to the caller thread.
use std::cell::Cell;

thread_local! { static VIEWS: Cell<Option<usize>> = const { Cell::new(None) }; }

struct Restore(Option<usize>);

impl Drop for Restore {
    fn drop(&mut self) {
        VIEWS.set(self.0);
    }
}

pub fn observe_conditional_views_for_test<T>(run: impl FnOnce() -> T) -> (T, usize) {
    let _restore = Restore(VIEWS.replace(Some(0)));
    let result = run();
    (result, VIEWS.get().expect("active Bridge view recorder"))
}

pub(in crate::conditional_execution) fn record_view() {
    VIEWS.with(|views| {
        if let Some(count) = views.get() {
            views.set(Some(count + 1));
        }
    });
}
