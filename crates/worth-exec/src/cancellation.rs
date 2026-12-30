//! Cancellation: one owner may stop a request, everything under it may only
//! observe. The first stop wins and is never replaced.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{
    mpsc::{self, SyncSender},
    Arc, Mutex,
};
use std::time::Duration;

use crate::Error;

#[derive(Debug, Default)]
struct Stop {
    cause: AtomicU8,
    wake: Notification,
}

const RUNNING: u8 = 0;
const CANCELLED: u8 = 1;
const TIMED_OUT: u8 = 2;

/// The one handle that can stop a request: by cancelling it, or by timing
/// it out when the requester's deadline passes. Reading a clock is the
/// owner's business; this crate never does.
#[derive(Clone, Debug, Default)]
pub struct CancellationSource {
    state: Arc<Stop>,
}

impl CancellationSource {
    pub fn new() -> Self {
        Self::default()
    }

    /// An observe-only view of this source.
    pub fn token(&self) -> CancellationToken {
        CancellationToken {
            states: Some(Arc::from([Arc::clone(&self.state)])),
        }
    }

    /// Stops the request as cancelled, unless it already stopped.
    pub fn cancel(&self) {
        self.stop_with(CANCELLED);
    }

    /// Stops the request as timed out, unless it already stopped.
    pub fn time_out(&self) {
        self.stop_with(TIMED_OUT);
    }

    /// Whether the request was stopped, by either cause.
    pub fn is_cancelled(&self) -> bool {
        self.state.cause.load(Ordering::Acquire) != RUNNING
    }

    fn stop_with(&self, cause: u8) {
        // Only the first stop is recorded. The exchange fails exactly when
        // another stop already won the race, and that stop stays.
        if self
            .state
            .cause
            .compare_exchange(RUNNING, cause, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            self.state.wake.notify();
        }
    }
}

/// An observe-only view of a [`CancellationSource`]. A token cannot cancel:
///
/// ```compile_fail
/// let source = worth_exec::CancellationSource::new();
/// source.token().cancel();
/// ```
///
/// A caller takes its token from a source it owns; only platform-owned work
/// takes [`uncancellable_token`].
#[derive(Clone, Debug)]
pub struct CancellationToken {
    states: Option<Arc<[Arc<Stop>]>>,
}

/// A token no source can stop, for platform-owned work no requester may
/// abandon partway, including standalone law checks. No facade
/// re-exports it, and `tools/choke_audit` confines its callers.
pub const fn uncancellable_token() -> CancellationToken {
    CancellationToken { states: None }
}

impl CancellationToken {
    /// Whether the request was stopped, cancelled or timed out.
    pub fn is_cancelled(&self) -> bool {
        self.stopped().is_some()
    }

    /// The stop the request's source chose, if it stopped.
    pub fn stopped(&self) -> Option<Error> {
        self.sources()
            .iter()
            .find_map(|state| match state.cause.load(Ordering::Acquire) {
                CANCELLED => Some(Error::Cancelled),
                TIMED_OUT => Some(Error::TimedOut),
                _ => None,
            })
    }

    fn sources(&self) -> &[Arc<Stop>] {
        self.states.as_deref().unwrap_or_default()
    }

    /// Narrow a request without letting a subaction shed a caller's stop.
    #[must_use]
    pub fn or(&self, other: Self) -> Self {
        if self.states.is_none() {
            return other;
        }
        let mut states = self.sources().to_vec();
        for source in other.sources() {
            if !states.iter().any(|s| Arc::ptr_eq(s, source)) {
                states.push(source.clone());
            }
        }
        Self {
            states: Some(states.into()),
        }
    }
}

/// A one-shot notification. Each blocking caller listens for completion
/// and cancellation through the same private channel.
#[derive(Debug, Default)]
pub struct Notification {
    listeners: Mutex<Listeners>,
}

#[derive(Debug, Default)]
struct Listeners {
    notified: bool,
    waiting: Vec<Arc<SyncSender<()>>>,
}

impl Notification {
    fn lock(&self) -> std::sync::MutexGuard<'_, Listeners> {
        self.listeners
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn notified(&self) -> bool {
        self.lock().notified
    }

    pub fn notify(&self) {
        let waiting = {
            let mut listeners = self.lock();
            listeners.notified = true;
            std::mem::take(&mut listeners.waiting)
        };
        for sender in waiting {
            let _already_awake = sender.try_send(());
        }
    }

    // Check and register under one lock. A notification racing registration
    // is either already visible or will find the sender.
    fn listen(&self, sender: &Arc<SyncSender<()>>) {
        let mut listeners = self.lock();
        if listeners.notified {
            let _already_awake = sender.try_send(());
        } else {
            listeners.waiting.push(sender.clone());
        }
    }

    fn forget(&self, sender: &Arc<SyncSender<()>>) {
        self.lock()
            .waiting
            .retain(|other| !Arc::ptr_eq(other, sender));
    }

    /// Wait without a deadline for work that cannot be abandoned.
    pub fn wait(&self) {
        let (send, recv) = mpsc::sync_channel(1);
        self.listen(&Arc::new(send));
        let _notified = recv.recv();
    }

    /// True only when completion wins before timeout and cancellation.
    pub fn wait_unless_cancelled(&self, cancel: &CancellationToken, timeout: Duration) -> bool {
        let (send, recv) = mpsc::sync_channel(1);
        let send = Arc::new(send);
        self.listen(&send);
        for stop in cancel.sources() {
            stop.wake.listen(&send);
        }
        let woke = recv.recv_timeout(timeout).is_ok();
        self.forget(&send);
        for stop in cancel.sources() {
            stop.wake.forget(&send);
        }
        woke && !cancel.is_cancelled()
    }
}
