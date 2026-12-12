//! One pressure decision for staged bytes and assigned WAL work.
use crate::Error;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(crate) struct Capacity {
    staged: u64,
    available: Option<u64>,
}
impl Capacity {
    pub(crate) fn available(&mut self, remaining: Option<u64>) {
        self.available = remaining;
    }
    pub(crate) fn staged(&self) -> u64 {
        self.staged
    }
}

#[derive(Default)]
pub(super) struct Reservation {
    shared: Arc<Mutex<Capacity>>,
    bytes: u64,
}
impl Reservation {
    pub(super) fn attach(shared: Arc<Mutex<Capacity>>, bytes: u64) -> Self {
        let mut budget = shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        budget.staged = budget.staged.saturating_add(bytes);
        drop(budget);
        Self { shared, bytes }
    }
    pub(super) fn set(&mut self, bytes: u64) -> Result<(), Error> {
        let mut budget = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let total = (budget.staged - self.bytes)
            .checked_add(bytes)
            .ok_or(Error::Exhausted)?;
        if bytes > self.bytes && budget.available.is_some_and(|room| total > room) {
            return Err(Error::ArchivePressure);
        }
        budget.staged = total;
        self.bytes = bytes;
        Ok(())
    }
}
impl Drop for Reservation {
    fn drop(&mut self) {
        drop(self.set(0));
    }
}
