use super::{Error, FrontDoorOp, Home};
use std::sync::{Arc, Mutex, Weak};
type Notify = dyn Fn() + Send + Sync;

/// Keeps a due-work callback subscribed. Dropping it releases the callback.
pub struct DueWork {
    _notify: Arc<Notify>,
}
#[derive(Default)]
pub(crate) struct Listeners(Mutex<Vec<Weak<Notify>>>);
impl Listeners {
    pub(crate) fn notify(&self) {
        let listeners = {
            let mut slots = self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            slots.retain(|s| s.strong_count() > 0);
            slots.iter().filter_map(Weak::upgrade).collect::<Vec<_>>()
        };
        for listener in listeners {
            listener();
        }
    }
}
impl<P> Home<P> {
    /// Schedule a deadline and ledger recheck after publication. The
    /// callback should only wake the owner, never perform the work inline.
    pub fn on_due_work(&self, notify: impl Fn() + Send + Sync + 'static) -> Result<DueWork, Error> {
        self.core.admit(FrontDoorOp::Schedules)?;
        let callback: Arc<Notify> = Arc::new(notify);
        self.core.due.0.lock()?.push(Arc::downgrade(&callback));
        Ok(DueWork { _notify: callback })
    }
}
