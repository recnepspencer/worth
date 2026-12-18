//! Debug-only callback scope shared by the installed producers and their pins.
use std::sync::{Mutex, PoisonError};

#[derive(Default)]
pub(crate) struct Settlement {
    active: Mutex<Vec<std::thread::ThreadId>>,
}

impl Settlement {
    pub(crate) fn enter(&self) -> Scope<'_> {
        self.active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(std::thread::current().id());
        Scope(self)
    }

    pub(crate) fn check(&self) {
        let active = self
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&std::thread::current().id());
        assert!(
            !active,
            "untracked PinnedSnapshot read in producer: use Confined or ProducerReads"
        );
    }
}

pub(crate) struct Scope<'a>(&'a Settlement);

impl Drop for Scope<'_> {
    fn drop(&mut self) {
        let mut active = self.0.active.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(i) = active
            .iter()
            .rposition(|id| *id == std::thread::current().id())
        {
            active.swap_remove(i);
        }
    }
}
