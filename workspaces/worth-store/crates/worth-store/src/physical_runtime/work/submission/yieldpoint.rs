use std::{
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

#[derive(Clone)]
pub struct CertificationPhysicalSubmissionPauseGate {
    shared: Arc<PauseState>,
}

struct PauseState {
    state: Mutex<PauseProgress>,
    changed: Condvar,
}

struct PauseProgress {
    arrivals: usize,
    released: bool,
}

impl CertificationPhysicalSubmissionPauseGate {
    pub(in crate::physical_runtime::work) fn new() -> Self {
        Self {
            shared: Arc::new(PauseState {
                state: Mutex::new(PauseProgress {
                    arrivals: 0,
                    released: false,
                }),
                changed: Condvar::new(),
            }),
        }
    }

    pub fn await_arrivals(&self, expected: usize) -> bool {
        let progress = self
            .shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (progress, _) = self
            .shared
            .changed
            .wait_timeout_while(progress, Duration::from_secs(5), |progress| {
                progress.arrivals < expected
            })
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        !(progress.arrivals < expected)
    }

    pub fn release(&self) {
        let mut progress = self
            .shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        progress.released = true;
        self.shared.changed.notify_all();
    }

    pub(in crate::physical_runtime::work) fn arrive_and_wait(&self) {
        let mut progress = self
            .shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        progress.arrivals += 1;
        self.shared.changed.notify_all();
        while !progress.released {
            progress = self
                .shared
                .changed
                .wait(progress)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}
