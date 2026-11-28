//! Bounded loss and reclamation for independent consumers of a live window.
use super::*;

impl<Event> Cursor<Event> {
    pub(super) fn read_after(&self) -> u64 {
        self.through.max(self.discarded_through)
    }

    pub(super) fn release_rejected_prefix(
        &mut self,
        published_through: u64,
    ) -> Option<Arc<VecDeque<Arc<BridgeLiveDelivery<Event>>>>> {
        let prefix = self.rejected_prefix.as_ref()?;
        if self.acknowledged_missed.rejected != self.missed.rejected
            || prefix
                .back()
                .is_some_and(|entry| entry.sequence > self.through)
        {
            return None;
        }
        self.discarded_through = published_through;
        self.rejected_prefix.take()
    }
}

impl<Event> WindowState<Event> {
    pub(super) fn wakes(&self) -> Vec<Arc<BridgeLiveSubscriptionWake>> {
        self.consumers
            .values()
            .filter_map(|cursor| cursor.wake.clone())
            .collect()
    }

    pub(super) fn overflow(
        &mut self,
        posture: BackpressurePosture,
    ) -> Vec<Arc<BridgeLiveDelivery<Event>>> {
        match posture {
            BackpressurePosture::OverflowMarker => {
                let oldest = self.entries.front().expect("full bounded window").sequence;
                let through = self.through - 1;
                for cursor in self.consumers.values_mut() {
                    let after = cursor.read_after();
                    if after < oldest {
                        cursor.missed.overflowed += through - after;
                        cursor.discarded_through = through;
                    }
                }
                self.reclaim()
            }
            BackpressurePosture::DropOldest => {
                self.discard(1, |missed, count| missed.dropped_oldest += count)
            }
            BackpressurePosture::BlockOrReject => self.detach_full_consumers(),
        }
    }

    fn detach_full_consumers(&mut self) -> Vec<Arc<BridgeLiveDelivery<Event>>> {
        let oldest = self.entries.front().expect("full bounded window").sequence;
        // Full consumers share the same immutable prefix. Faster consumers
        // retain their claims on the suffix and can accept the incoming event.
        let mut prefix = None;
        for cursor in self.consumers.values_mut() {
            if cursor.rejected_prefix.is_none() && cursor.read_after() < oldest {
                let prefix = prefix.get_or_insert_with(|| Arc::new(self.entries.clone()));
                cursor.rejected_prefix = Some(Arc::clone(prefix));
                cursor.missed.rejected += 1;
            }
        }
        self.reclaim()
    }

    pub(super) fn count_rejections(&mut self) {
        for cursor in self.consumers.values_mut() {
            if cursor.rejected_prefix.is_some() {
                cursor.missed.rejected += 1;
            }
        }
    }

    pub(super) fn discard(
        &mut self,
        count: usize,
        add: impl Fn(&mut BridgeLiveMissedDeliveries, u64),
    ) -> Vec<Arc<BridgeLiveDelivery<Event>>> {
        let discarded: Vec<_> = self
            .entries
            .drain(..count.min(self.entries.len()))
            .collect();
        let first = discarded.first().map(|entry| entry.sequence);
        let last = discarded.last().map(|entry| entry.sequence);
        // Rejections are possible only in BlockOrReject, which never discards.
        // In discarding windows retained entry sequences are consecutive.
        if let Some((first, last)) = first.zip(last) {
            for cursor in self.consumers.values_mut() {
                let lost = last.saturating_sub(cursor.read_after().max(first - 1));
                add(&mut cursor.missed, lost);
            }
        }
        discarded
    }

    pub(super) fn reclaim(&mut self) -> Vec<Arc<BridgeLiveDelivery<Event>>> {
        let through = self
            .consumers
            .values()
            .filter(|cursor| cursor.rejected_prefix.is_none())
            .map(Cursor::read_after)
            .min();
        let count = self
            .entries
            .partition_point(|entry| through.is_none_or(|through| entry.sequence <= through));
        self.entries.drain(..count).collect()
    }
}
