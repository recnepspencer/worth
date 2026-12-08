//! Cancellation: one owner may cancel, everything under it may only observe.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The one handle that can cancel a request.
#[derive(Clone, Debug, Default)]
pub struct CancellationSource {
    cancelled: Arc<AtomicBool>,
}

impl CancellationSource {
    pub fn new() -> Self {
        Self::default()
    }

    /// An observe-only view of this source.
    pub fn token(&self) -> CancellationToken {
        CancellationToken {
            cancelled: Some(Arc::clone(&self.cancelled)),
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

/// An observe-only view of a [`CancellationSource`]. A token cannot cancel:
///
/// ```compile_fail
/// let source = worth_exec::CancellationSource::new();
/// source.token().cancel();
/// ```
#[derive(Clone, Debug, Default)]
pub struct CancellationToken {
    cancelled: Option<Arc<AtomicBool>>,
}

impl CancellationToken {
    /// A token that is never cancelled.
    pub const fn never() -> Self {
        Self { cancelled: None }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled
            .as_ref()
            .is_some_and(|cancelled| cancelled.load(Ordering::Acquire))
    }
}
