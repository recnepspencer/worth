//! Unit-test controls that panic or hold the next upkeep cycle.
use super::UpkeepSignal;
use std::sync::Arc;

impl UpkeepSignal {
    pub(in crate::checkpoint) fn panic_next_cycle(&self) {
        self.lock().panic_next_cycle = true;
    }

    /// The next cycle holds its Home parts until the worker is cancelled.
    /// The probe reports whether it is holding and whether the thread exited.
    pub(in crate::checkpoint) fn hold_next_cycle(
        self: Arc<Self>,
    ) -> impl Fn() -> (bool, bool) + use<> {
        self.lock().hold_next_cycle = true;
        move || {
            let state = self.lock();
            (state.holding, state.exited)
        }
    }
}
