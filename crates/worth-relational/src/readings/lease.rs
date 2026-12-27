//! Dropping a lease retires its node independently of the cached output.
use super::{Arc, AtomicBool, Ordering, ReadingId, Retired};

#[must_use]
pub struct ReadingLease {
    pub(super) id: ReadingId,
    pub(super) live: Arc<AtomicBool>,
    pub(super) retired: Retired,
}
impl ReadingLease {
    pub fn id(&self) -> ReadingId {
        self.id
    }
    pub fn is_live(&self) -> bool {
        self.live.load(Ordering::Acquire)
    }
}
impl Drop for ReadingLease {
    fn drop(&mut self) {
        if self.live.swap(false, Ordering::AcqRel) {
            self.retired
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(self.id);
        }
    }
}
