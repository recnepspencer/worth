//! Share delivery windows for one publication owner and its subscription scopes.
use std::{collections::BTreeMap, sync::Arc};

use super::{
    BridgeLivePublicationWakes, BridgeLivePublicationWindow, BridgeLiveResumeBasis,
    BridgeLiveSubscriptionConsumer, BridgeLiveSubscriptionWake,
};

pub struct BridgeLivePublicationGroup<Key, Event> {
    windows: BTreeMap<Key, Arc<BridgeLivePublicationWindow<Event>>>,
}

impl<Key, Event> Default for BridgeLivePublicationGroup<Key, Event> {
    fn default() -> Self {
        Self {
            windows: BTreeMap::new(),
        }
    }
}

impl<Key: Ord, Event> BridgeLivePublicationGroup<Key, Event> {
    pub fn subscribe(
        &mut self,
        key: Key,
        wake: Option<Arc<BridgeLiveSubscriptionWake>>,
        open: impl FnOnce() -> Option<BridgeLivePublicationWindow<Event>>,
    ) -> Option<BridgeLiveSubscriptionConsumer<Arc<Event>>> {
        match self.windows.entry(key) {
            std::collections::btree_map::Entry::Occupied(window) => window.get().add_consumer(wake),
            std::collections::btree_map::Entry::Vacant(slot) => {
                let window = open()?;
                let consumer = window.add_consumer(wake)?;
                slot.insert(Arc::new(window));
                Some(consumer)
            }
        }
    }

    /// Detach empty windows. Drop the returned custody outside the owner's gate.
    pub fn detach_unowned(&mut self, key: &Key) -> Option<Arc<BridgeLivePublicationWindow<Event>>> {
        if self.windows.get(key)?.has_consumers() {
            return None;
        }
        self.windows.remove(key)
    }

    pub fn window_count(&self) -> usize {
        self.windows.len()
    }

    pub fn retained_events(&self) -> impl Iterator<Item = Arc<Event>> + '_ {
        self.windows
            .values()
            .flat_map(|window| window.retained_events())
    }

    /// Capture the admitted audience while the publication owner's gate is held.
    /// Selection and wake callbacks run only after that gate is released.
    pub fn dispatch(&self) -> BridgeLivePublicationDispatch<Event> {
        BridgeLivePublicationDispatch(self.windows.values().cloned().collect())
    }

    /// Retain only the window of the publication's exact scope.
    pub fn dispatch_scope(&self, key: &Key) -> Option<Arc<BridgeLivePublicationWindow<Event>>> {
        self.windows.get(key).cloned()
    }
}

pub struct BridgeLivePublicationDispatch<Event>(Vec<Arc<BridgeLivePublicationWindow<Event>>>);

impl<Event> BridgeLivePublicationDispatch<Event> {
    pub fn publish(self, event: Arc<Event>, basis: Option<BridgeLiveResumeBasis>) {
        self.enqueue(event, basis).wake();
    }

    /// Queue the publication in source order. The owning operation decides
    /// when it is safe to invoke the captured consumer wakers.
    pub fn enqueue(
        self,
        event: Arc<Event>,
        basis: Option<BridgeLiveResumeBasis>,
    ) -> BridgeLivePublicationWakes {
        let mut wakes = BridgeLivePublicationWakes::default();
        for window in self.0 {
            wakes.extend(window.enqueue(Arc::clone(&event), basis));
        }
        wakes
    }

    pub fn close(self) {
        for window in self.0 {
            window.close();
        }
    }
}
