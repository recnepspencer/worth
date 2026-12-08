//! Guards that keep pages alive or resident.

use std::sync::Arc;

use crate::cache::FrameKey;
use crate::kernel::{PinLifecycleState, PinTransitionError};
use crate::pages::node_store::PagesInner;
use crate::{Error, PageRef, SharedCachePool};

/// Keeps a root and everything reachable from it out of checkpoint
/// collection while the pin lives (a reader holding an old snapshot).
///
/// Dropping the pin moves it `Active -> Expiring -> Expired`; a pin with a
/// reader loan in flight stays `Expiring`, and therefore protecting, until
/// the loan returns.
pub struct RootPin {
    inner: Arc<PagesInner>,
    pin_id: u64,
    root: PageRef,
}

impl RootPin {
    pub(crate) fn new(inner: Arc<PagesInner>, pin_id: u64, root: PageRef) -> Self {
        Self {
            inner,
            pin_id,
            root,
        }
    }

    pub fn root(&self) -> PageRef {
        self.root
    }

    /// Reads `page` under a reader loan on this pin, so the pin cannot
    /// expire while the read is in flight.
    pub fn read(&self, page: PageRef) -> Result<Arc<[u8]>, Error> {
        self.inner
            .state()
            .pins
            .acquire_reader_loan(self.pin_id)
            .map_err(refusal)?;
        let bytes = self.inner.read(page);
        self.inner
            .state()
            .pins
            .release_reader_loan(self.pin_id)
            .map_err(refusal)?;
        bytes
    }
}

fn refusal(error: PinTransitionError) -> Error {
    let reason = match error {
        PinTransitionError::DuplicatePinId => "the pin id is already in use",
        PinTransitionError::PinNotFound => "the pin is not in the pin table",
        PinTransitionError::ParentPinNotActive => "the parent pin is not active",
        PinTransitionError::LeaseNotActive => "the pin is expiring and admits no new readers",
        PinTransitionError::CounterOverflow => "the pin's counters are exhausted",
    };
    Error::PinRefused { reason }
}

impl Drop for RootPin {
    fn drop(&mut self) {
        let mut state = self.inner.state();
        let mut expired = false;
        for _ in 0..2 {
            if let Ok(next) = state.pins.expire_lease(self.pin_id) {
                expired = next == PinLifecycleState::Expired;
            }
        }
        if expired {
            state.pins.forget_expired(self.pin_id);
            state.pinned_roots.remove(&self.pin_id);
        }
    }
}

/// Keeps one page's frame resident in the cache while it lives.
pub struct PinnedFrame {
    pool: SharedCachePool,
    key: FrameKey,
    page: PageRef,
}

impl PinnedFrame {
    pub(crate) fn new(pool: SharedCachePool, key: FrameKey, page: PageRef) -> Self {
        Self { pool, key, page }
    }

    pub fn page(&self) -> PageRef {
        self.page
    }
}

impl Drop for PinnedFrame {
    fn drop(&mut self) {
        self.pool.unpin(self.key, self.page.generation());
    }
}
