//! Cancellation: one owner may stop a request, everything under it may only
//! observe. The first stop wins and is never replaced.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use crate::Error;

const RUNNING: u8 = 0;
const CANCELLED: u8 = 1;
const TIMED_OUT: u8 = 2;

/// The one handle that can stop a request: by cancelling it, or by timing
/// it out when the requester's deadline passes. Reading a clock is the
/// owner's business; this crate never does.
#[derive(Clone, Debug, Default)]
pub struct CancellationSource {
    state: Arc<AtomicU8>,
}

impl CancellationSource {
    pub fn new() -> Self {
        Self::default()
    }

    /// An observe-only view of this source.
    pub fn token(&self) -> CancellationToken {
        CancellationToken {
            state: Some(Arc::clone(&self.state)),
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
        self.state.load(Ordering::Acquire) != RUNNING
    }

    fn stop_with(&self, cause: u8) {
        // Only the first stop is recorded. The exchange fails exactly when
        // another stop already won the race, and that stop stays.
        if let Err(_earlier_stop) =
            self.state
                .compare_exchange(RUNNING, cause, Ordering::AcqRel, Ordering::Acquire)
        {}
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
    state: Option<Arc<AtomicU8>>,
}

/// A token no source can stop, for platform-owned work no requester may
/// abandon partway: commit settlement and standalone law checks. No facade
/// re-exports it, and `tools/choke_audit` confines its callers.
pub const fn uncancellable_token() -> CancellationToken {
    CancellationToken { state: None }
}

impl CancellationToken {
    /// Whether the request was stopped, cancelled or timed out.
    pub fn is_cancelled(&self) -> bool {
        self.stopped().is_some()
    }

    /// The stop the request's source chose, if it stopped.
    pub fn stopped(&self) -> Option<Error> {
        match self.state.as_ref()?.load(Ordering::Acquire) {
            CANCELLED => Some(Error::Cancelled),
            TIMED_OUT => Some(Error::TimedOut),
            _ => None,
        }
    }
}
