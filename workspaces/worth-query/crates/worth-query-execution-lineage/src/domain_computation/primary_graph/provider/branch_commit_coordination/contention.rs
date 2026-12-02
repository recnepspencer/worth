//! Certification at actual contention on this runtime's existing commit lane.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Condvar, Mutex,
};
use std::time::Duration;
use worth_runtime_world::facade::ProductBranchIncarnation;

#[derive(Default)]
pub struct ContentionControl {
    armed: AtomicBool,
    pending: Mutex<Option<Arc<Receipt>>>,
}
#[derive(Default)]
struct Receipt {
    state: Mutex<Contention>,
    changed: Condvar,
}
#[derive(Default)]
struct Contention {
    occurrence: Option<ProductBranchIncarnation>,
    hold: Option<Duration>,
}

/// Closed certification control. It can park a contender but grants no lane access.
pub struct WorthQueryApplicationBranchCommitContentionForTest {
    owner: Arc<ContentionControl>,
    receipt: Arc<Receipt>,
}
impl ContentionControl {
    pub fn arm(self: &Arc<Self>) -> WorthQueryApplicationBranchCommitContentionForTest {
        let receipt = Arc::new(Receipt::default());
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        assert!(
            pending.is_none(),
            "one receiver contention recorder may be armed"
        );
        *pending = Some(Arc::clone(&receipt));
        self.armed.store(true, Ordering::Release);
        WorthQueryApplicationBranchCommitContentionForTest {
            owner: Arc::clone(self),
            receipt,
        }
    }
    pub fn armed(&self) -> bool {
        self.armed.load(Ordering::Acquire)
    }
    /// Called ONLY after this actual existing lane mutex reports WouldBlock.
    pub fn observe(&self, occurrence: ProductBranchIncarnation) {
        let receipt = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let Some(receipt) = receipt else { return };
        let mut state = receipt.state.lock().unwrap_or_else(|e| e.into_inner());
        let first = state.occurrence.replace(occurrence).is_none();
        receipt.changed.notify_all();
        if let Some(timeout) = state.hold.filter(|_| first) {
            let (state, _) = receipt
                .changed
                .wait_timeout_while(state, timeout, |state| state.hold.is_some())
                .unwrap_or_else(|e| e.into_inner());
            assert!(
                state.hold.is_none(),
                "contender was not released before the backstop"
            );
        }
    }
}
impl WorthQueryApplicationBranchCommitContentionForTest {
    /// Defer the first observed contender before it enters the ordinary lock.
    pub fn hold_contender(&self, backstop: Duration) {
        let mut state = self.receipt.state.lock().unwrap_or_else(|e| e.into_inner());
        assert!(state.occurrence.is_none(), "arm before a contender arrives");
        state.hold = Some(backstop);
    }

    pub fn release_contender(&self) {
        self.receipt
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .hold = None;
        self.receipt.changed.notify_all();
    }

    pub fn wait_until_blocked(&self, timeout: Duration) -> bool {
        let observed = self.receipt.state.lock().unwrap_or_else(|e| e.into_inner());
        self.receipt
            .changed
            .wait_timeout_while(observed, timeout, |state| state.occurrence.is_none())
            .unwrap_or_else(|e| e.into_inner())
            .0
            .occurrence
            .is_some()
    }
}
impl Drop for WorthQueryApplicationBranchCommitContentionForTest {
    fn drop(&mut self) {
        self.release_contender();
        let mut pending = self.owner.pending.lock().unwrap_or_else(|e| e.into_inner());
        if pending
            .as_ref()
            .is_some_and(|receipt| Arc::ptr_eq(receipt, &self.receipt))
        {
            pending.take();
            self.owner.armed.store(false, Ordering::Release);
        }
    }
}
