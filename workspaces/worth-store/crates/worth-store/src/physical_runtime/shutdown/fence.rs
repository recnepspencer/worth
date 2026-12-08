use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use super::{ShutdownFenceDenial, ShutdownFlushPolicy, ShutdownReport};

// Admission and fencing must share a modification order. The low bits count
// live guards. FENCED stays set after CLOSED publishes a successful close.
const FENCED: u64 = 1 << 63;
const CLOSED: u64 = 1 << 62;
const INFLIGHT_MASK: u64 = CLOSED - 1;

pub(in crate::physical_runtime) struct ShutdownFence {
    admission: AtomicU64,
    drain: Mutex<Drain>,
    changed: Condvar,
}

impl ShutdownFence {
    pub(in crate::physical_runtime) fn new() -> Self {
        Self {
            admission: AtomicU64::new(0),
            drain: Mutex::new(Drain {
                drained_inflight_ops: 0,
                #[cfg(feature = "certification-test-authority")]
                waiting_for_operations: false,
                close: CloseState::Pending,
            }),
            changed: Condvar::new(),
        }
    }

    /// Admits an operation with constant space and a lock-free atomic update.
    pub(in crate::physical_runtime) fn enter_op(
        &self,
    ) -> Result<InFlightOpGuard<'_>, ShutdownFenceDenial> {
        self.admit()?;
        Ok(InFlightOpGuard { fence: self })
    }

    pub(in crate::physical_runtime) fn enter_owned(
        self: &Arc<Self>,
    ) -> Result<OwnedInFlightOpGuard, ShutdownFenceDenial> {
        self.admit()?;
        Ok(OwnedInFlightOpGuard {
            fence: Arc::clone(self),
        })
    }

    pub(in crate::physical_runtime) fn check_open(&self) -> Result<(), ShutdownFenceDenial> {
        Self::denial(self.admission.load(Ordering::Acquire)).map_or(Ok(()), Err)
    }

    fn admit(&self) -> Result<(), ShutdownFenceDenial> {
        let mut admission = self.admission.load(Ordering::Acquire);
        while admission & FENCED == 0 {
            assert!(admission & INFLIGHT_MASK < INFLIGHT_MASK);
            match self.admission.compare_exchange_weak(
                admission,
                admission + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Ok(()),
                Err(current) => admission = current,
            }
        }

        Err(Self::denial(admission).expect("admission was fenced"))
    }

    fn denial(admission: u64) -> Option<ShutdownFenceDenial> {
        if admission & CLOSED != 0 {
            Some(ShutdownFenceDenial::AlreadyShutDown)
        } else if admission & FENCED != 0 {
            Some(ShutdownFenceDenial::ShuttingDown)
        } else {
            None
        }
    }

    /// Fences new operations in one atomic update, including across clones.
    pub(in crate::physical_runtime) fn begin_shutdown(&self) {
        self.admission.fetch_or(FENCED, Ordering::AcqRel);
    }

    /// Waits for admitted work and the current close attempt. A failed attempt
    /// leaves admission fenced and allows a waiting or subsequent caller to
    /// attempt close with its own policy. The callback must be safe to retry
    /// after a partial close and must not wait on this fence's completion.
    pub(in crate::physical_runtime) fn finish_shutdown<F, E>(
        &self,
        policy: ShutdownFlushPolicy,
        close_once: F,
    ) -> Result<ShutdownReport, E>
    where
        F: FnOnce(ShutdownFlushPolicy) -> Result<(u64, u64), E>,
    {
        self.begin_shutdown();
        let attempt = match self.wait_for_close_turn() {
            CloseTurn::Attempt(attempt) => attempt,
            CloseTurn::Complete(report) => return Ok(report),
        };

        let (final_materialized_generation, durable_wal_lsn) = close_once(policy)?;
        Ok(attempt.complete(final_materialized_generation, durable_wal_lsn))
    }

    pub(in crate::physical_runtime) fn await_admitted_operations(&self) {
        drop(self.drained());
    }

    fn drained(&self) -> std::sync::MutexGuard<'_, Drain> {
        let mut drain = self.drain.lock().expect("shutdown drain poisoned");
        while self.admission.load(Ordering::Acquire) & INFLIGHT_MASK != 0 {
            #[cfg(feature = "certification-test-authority")]
            {
                drain.waiting_for_operations = true;
                self.changed.notify_all();
            }
            drain = self.changed.wait(drain).expect("shutdown drain poisoned");
        }
        #[cfg(feature = "certification-test-authority")]
        {
            drain.waiting_for_operations = false;
        }
        drain
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) fn await_observed_drain(
        &self,
        timeout: std::time::Duration,
    ) -> bool {
        let drain = self.drain.lock().expect("shutdown drain poisoned");
        let (drain, _) = self
            .changed
            .wait_timeout_while(drain, timeout, |drain| !drain.waiting_for_operations)
            .expect("shutdown drain poisoned");
        drain.waiting_for_operations
    }

    fn wait_for_close_turn(&self) -> CloseTurn<'_> {
        let mut drain = self
            .changed
            .wait_while(self.drained(), |drain| {
                matches!(drain.close, CloseState::Closing)
            })
            .expect("shutdown drain poisoned");

        if let CloseState::Complete(report) = &drain.close {
            return CloseTurn::Complete(ShutdownReport {
                already_shut_down: true,
                ..report.clone()
            });
        }

        drain.close = CloseState::Closing;
        CloseTurn::Attempt(CloseAttempt {
            fence: self,
            drained_inflight_ops: drain.drained_inflight_ops,
            report: None,
        })
    }

    fn leave_op(&self) {
        // While running, dropping a guard takes neither a lock nor a wakeup.
        let mut admission = self.admission.load(Ordering::Relaxed);
        while admission & FENCED == 0 {
            match self.admission.compare_exchange_weak(
                admission,
                admission - 1,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => return,
                Err(current) => admission = current,
            }
        }

        // After fencing, serialize the last drop with the wait predicate so
        // the waiter cannot miss the wakeup or observe a short drain count.
        let mut drain = self.drain.lock().expect("shutdown drain poisoned");
        drain.drained_inflight_ops += 1;
        let previous = self.admission.fetch_sub(1, Ordering::AcqRel);
        drop(drain);
        if previous & INFLIGHT_MASK == 1 {
            self.changed.notify_all();
        }
    }
}

/// Keeps physical resources live through the whole admitted operation.
#[must_use = "hold the guard until the admitted operation has finished"]
pub(in crate::physical_runtime) struct InFlightOpGuard<'a> {
    fence: &'a ShutdownFence,
}

impl Drop for InFlightOpGuard<'_> {
    fn drop(&mut self) {
        self.fence.leave_op();
    }
}

/// An operation that must keep its admission while mutating its own handle.
pub(in crate::physical_runtime) struct OwnedInFlightOpGuard {
    fence: Arc<ShutdownFence>,
}

impl Drop for OwnedInFlightOpGuard {
    fn drop(&mut self) {
        self.fence.leave_op();
    }
}

struct Drain {
    drained_inflight_ops: u64,
    #[cfg(feature = "certification-test-authority")]
    waiting_for_operations: bool,
    close: CloseState,
}

enum CloseState {
    Pending,
    Closing,
    Complete(ShutdownReport),
}

enum CloseTurn<'a> {
    Attempt(CloseAttempt<'a>),
    Complete(ShutdownReport),
}

/// Owns the sole close attempt while user code runs outside the mutex.
struct CloseAttempt<'a> {
    fence: &'a ShutdownFence,
    drained_inflight_ops: u64,
    report: Option<ShutdownReport>,
}

impl CloseAttempt<'_> {
    fn complete(
        mut self,
        final_materialized_generation: u64,
        durable_wal_lsn: u64,
    ) -> ShutdownReport {
        let report = ShutdownReport {
            already_shut_down: false,
            drained_inflight_ops: self.drained_inflight_ops,
            final_materialized_generation,
            durable_wal_lsn,
        };
        self.report = Some(report.clone());
        report
    }
}

impl Drop for CloseAttempt<'_> {
    fn drop(&mut self) {
        let mut drain = self.fence.drain.lock().expect("shutdown drain poisoned");
        drain.close = match self.report.take() {
            Some(report) => {
                self.fence.admission.fetch_or(CLOSED, Ordering::Release);
                CloseState::Complete(report)
            }
            None => CloseState::Pending,
        };
        drop(drain);
        self.fence.changed.notify_all();
    }
}
