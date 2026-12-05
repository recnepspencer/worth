//! Delivery of a typed publication already admitted by its owning runtime.
use std::sync::{Arc, Weak};

use super::engine::BridgeLiveSubscriptionEngine;

use super::window::DeliveryWindow;
use super::{
    BridgeLivePublicationWakes, BridgeLiveResumeBasis, BridgeLiveSubscriptionConsumer,
    BridgeLiveSubscriptionOptions, BridgeLiveSubscriptionWake, DeliveryCoalescing,
};

type EventSelection<Event> = Box<dyn Fn(&Event) -> bool + Send + Sync>;

/// Owns a Bridge delivery window for an external publication owner. Events
/// are data and confer no authority over Bridge, Signal, or Relational.
pub struct BridgeLivePublicationWindow<Event> {
    window: Arc<DeliveryWindow<Arc<Event>>>,
    selection: Option<EventSelection<Event>>,
    owner: Option<(Weak<BridgeLiveSubscriptionEngine>, u64)>,
}

impl<Event> BridgeLivePublicationWindow<Event> {
    pub fn new(options: BridgeLiveSubscriptionOptions) -> Option<Self> {
        if options.coalescing == DeliveryCoalescing::BoundedBatch(0) {
            return None;
        }
        Some(Self {
            window: Arc::new(DeliveryWindow::new(
                (crate::signal_runtime::fresh_signal_runtime_key(), 0),
                options,
            )),
            selection: None,
            owner: None,
        })
    }

    pub(super) fn owned(
        window: Arc<DeliveryWindow<Arc<Event>>>,
        owner: Weak<BridgeLiveSubscriptionEngine>,
        id: u64,
    ) -> Self {
        Self {
            window,
            selection: None,
            owner: Some((owner, id)),
        }
    }

    pub fn with_selection(mut self, selection: EventSelection<Event>) -> Self {
        self.selection = Some(selection);
        self
    }

    pub fn add_consumer(
        &self,
        wake: Option<Arc<BridgeLiveSubscriptionWake>>,
    ) -> Option<BridgeLiveSubscriptionConsumer<Arc<Event>>> {
        self.window.add_consumer(wake)
    }

    pub fn publish(&self, event: Arc<Event>, basis: Option<BridgeLiveResumeBasis>) {
        self.enqueue(event, basis).wake();
    }

    fn enqueue(
        &self,
        event: Arc<Event>,
        basis: Option<BridgeLiveResumeBasis>,
    ) -> BridgeLivePublicationWakes {
        match self
            .selection
            .as_ref()
            .map(|select| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| select(&event))))
        {
            None | Some(Ok(true)) => self.window.enqueue(event, basis),
            Some(Ok(false)) => BridgeLivePublicationWakes::default(),
            Some(Err(_)) => self.window.close_deferred(),
        }
    }

    pub fn has_consumers(&self) -> bool {
        self.window.has_consumers()
    }

    pub fn retained_events(&self) -> Vec<Arc<Event>> {
        self.window.retained_events()
    }

    pub fn close(&self) {
        self.window.close();
    }
}

impl<Event> Drop for BridgeLivePublicationWindow<Event> {
    fn drop(&mut self) {
        self.close();
        if let Some((owner, id)) = self.owner.as_ref()
            && let Some(owner) = owner.upgrade()
        {
            owner.unsubscribe_publications(*id);
        }
    }
}

#[cfg(test)]
mod tests;

mod group;
pub use group::{BridgeLivePublicationDispatch, BridgeLivePublicationGroup};
