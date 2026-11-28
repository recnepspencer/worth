use std::fmt;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, MutexGuard,
};

/// One terminal commit digest per admitted completion, shared by its clones.
/// The Signal runtime issues an admitted completion once. Releasing the last
/// capability also releases its deduplication state.
#[derive(Clone, Default)]
pub(crate) struct AsyncCompletionWritebackReceipt(Arc<WritebackState>);

#[derive(Default)]
struct WritebackState {
    signal_committed: AtomicBool,
    truth_commit_digest: Mutex<Option<Arc<str>>>,
}

impl AsyncCompletionWritebackReceipt {
    pub(crate) fn mark_signal_committed(&self) {
        self.0.signal_committed.store(true, Ordering::Release);
    }

    pub(crate) fn signal_committed(&self) -> bool {
        self.0.signal_committed.load(Ordering::Acquire)
    }

    pub(crate) fn try_reserve(&self) -> Option<MutexGuard<'_, Option<Arc<str>>>> {
        self.0.truth_commit_digest.try_lock().ok()
    }
}

impl fmt::Debug for AsyncCompletionWritebackReceipt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<opaque>")
    }
}

impl PartialEq for AsyncCompletionWritebackReceipt {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for AsyncCompletionWritebackReceipt {}
