//! One-shot observations of acknowledged World publication stages.
use super::RuntimeWorldOperationControlForTest;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, Weak,
};
struct Registration {
    identity: Arc<()>,
    observer: Box<dyn FnOnce() + Send>,
}
#[derive(Default)]
pub(super) struct PublicationStageSlot {
    armed: AtomicBool,
    pending: Mutex<Option<Registration>>,
}
pub struct RuntimeWorldPublicationStageObservationForTest {
    slot: Weak<PublicationStageSlot>,
    identity: Arc<()>,
}
impl RuntimeWorldOperationControlForTest {
    pub fn observe_recovered_continued_for_test(
        &self,
        observer: impl FnOnce() + Send + 'static,
    ) -> RuntimeWorldPublicationStageObservationForTest {
        self.recovered_disposition.arm(observer)
    }

    /// Observe the next acknowledged Signal plan before its original takes an owner effect.
    pub fn observe_planned_signal_leg_for_test(
        &self,
        observer: impl FnOnce() + Send + 'static,
    ) -> RuntimeWorldPublicationStageObservationForTest {
        self.planned_signal_leg.arm(observer)
    }

    pub(crate) fn recovered_continued_for_test(&self) {
        self.recovered_disposition.notify();
    }

    pub(crate) fn planned_signal_leg_committed_for_test(&self) {
        self.planned_signal_leg.notify();
    }
}
impl PublicationStageSlot {
    fn arm(
        self: &Arc<Self>,
        observer: impl FnOnce() + Send + 'static,
    ) -> RuntimeWorldPublicationStageObservationForTest {
        let identity = Arc::new(());
        let registration = Registration {
            identity: identity.clone(),
            observer: Box::new(observer),
        };
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        assert!(pending.is_none(), "one observation per publication stage");
        *pending = Some(registration);
        self.armed.store(true, Ordering::Release);
        RuntimeWorldPublicationStageObservationForTest {
            slot: Arc::downgrade(self),
            identity,
        }
    }

    fn notify(&self) {
        if !self.armed.load(Ordering::Acquire) {
            return;
        }
        let registration = {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            self.armed.store(false, Ordering::Release);
            pending.take()
        };
        if let Some(registration) = registration {
            (registration.observer)();
        }
    }
}
impl Drop for RuntimeWorldPublicationStageObservationForTest {
    fn drop(&mut self) {
        if let Some(slot) = self.slot.upgrade() {
            let registration = {
                let mut pending = slot.pending.lock().unwrap_or_else(|e| e.into_inner());
                if pending
                    .as_ref()
                    .is_some_and(|registration| Arc::ptr_eq(&registration.identity, &self.identity))
                {
                    slot.armed.store(false, Ordering::Release);
                    pending.take()
                } else {
                    None
                }
            };
            drop(registration);
        }
    }
}
