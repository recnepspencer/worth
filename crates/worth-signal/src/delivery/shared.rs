//! A publisher and self-retiring readers over one bounded delivery window.
use super::{Delivery, DeliveryWindow, SubscriberId, Wakes};
use crate::Error;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// A shared publication point. Subscribers start at the current revision.
pub struct SharedWindow<T>(Arc<Mutex<DeliveryWindow<T>>>);

impl<T> SharedWindow<T> {
    pub fn new(capacity: NonZeroUsize) -> Self {
        Self(Arc::new(Mutex::new(DeliveryWindow::new(capacity))))
    }

    fn lock(&self) -> MutexGuard<'_, DeliveryWindow<T>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn owns(&self, reader: &DeliveryCursor<T>) -> bool {
        Arc::ptr_eq(&self.0, &reader.window.0)
    }

    pub fn cursor(&self) -> DeliveryCursor<T> {
        DeliveryCursor {
            window: Self(self.0.clone()),
            id: self.lock().subscribe(),
        }
    }

    /// Derivations with no subscribers need not materialize their output.
    pub fn observed(&self) -> bool {
        self.lock().observed()
    }

    /// Capture the owed wakes. Notify only after releasing publication locks.
    pub fn publish(&self, item: T) -> Wakes {
        let (wakes, retired) = self.lock().publish_deferred(item);
        // A payload may own another cursor on this very window.
        drop(retired);
        wakes
    }
}

/// A single reader. Replacement and retirement release captured readers
/// outside the lock, even when they share this same window.
pub struct DeliveryCursor<T> {
    window: SharedWindow<T>,
    id: SubscriberId,
}

impl<T> DeliveryCursor<T> {
    /// Retained values in order, or a gap count before the retained tail.
    pub fn poll(&self) -> Result<(Vec<Arc<T>>, u64), Error> {
        Ok(match self.window.lock().poll(self.id)? {
            Delivery::Items(items) => (items, 0),
            Delivery::Lagged { missed } => (Vec::new(), missed),
        })
    }

    /// Whether anything was published since the last poll. It reads nothing
    /// and leaves the next wake as it was.
    pub fn pending(&self) -> bool {
        self.window.lock().pending(self.id)
    }

    /// For readers rebuilding from the latest facts, acknowledge even a
    /// lagged tail and rearm atomically with respect to the next publication.
    pub fn changed(&self) -> Result<bool, Error> {
        let mut window = self.window.lock();
        match window.poll(self.id)? {
            Delivery::Items(items) => Ok(!items.is_empty()),
            Delivery::Lagged { .. } => {
                window.poll(self.id)?;
                Ok(true)
            }
        }
    }

    /// Wake once on the first publication after catching up.
    pub fn listen(&self, callback: impl Fn() + Send + Sync + 'static) -> Result<(), Error> {
        let mut window = self.window.lock();
        let retired = window.wake(self.id)?;
        let result = window.replace(self.id, callback);
        drop(window);
        drop(retired);
        result
    }
}

impl<T> Drop for DeliveryCursor<T> {
    fn drop(&mut self) {
        let mut window = self.window.lock();
        let retired = window.wake(self.id);
        let _removed = window.unsubscribe(self.id);
        drop(window);
        drop(retired);
    }
}
