//! Scope the existing Bridge notification window to an observed source key.
use std::future::{poll_fn, Future};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::task::Poll;
use std::time::{Duration, Instant};

use worth_foundational::facade::EntityId;
use worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock;
use worth_runtime_bridge::facade::{
    BackpressurePosture, BridgeLivePublicationGroup, BridgeLivePublicationWindow,
    BridgeLiveSubscriptionConsumer, BridgeLiveSubscriptionOptions, BridgeLiveSubscriptionWake,
    DeliveryCoalescing,
};
use worth_runtime_world::facade::ProductBranchObservation;
use worth_signal::facade::{durability::InstalledSignalObservedChannel, NodeId};

use super::WorthQueryObservedRuntimeDenial as Denial;

const MAXIMUM_WATCHES: usize = 1024;

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct ObservedWatchScope {
    branch: u64,
    channel: NodeId,
    entity: EntityId,
}

impl ObservedWatchScope {
    pub(super) fn new(
        branch: &ProductBranchObservation,
        channel: &InstalledSignalObservedChannel,
        entity: EntityId,
    ) -> Self {
        Self {
            branch: branch.lifecycle_incarnation().ordinal(),
            channel: channel.identity(),
            entity,
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct ObservedWatchRegistry(Arc<Mutex<WatchWindows>>);

#[derive(Default)]
struct WatchWindows {
    active: usize,
    delivery: BridgeLivePublicationGroup<ObservedWatchScope, ()>,
}

pub struct WorthQueryObservedSignalWatch {
    consumer: Option<BridgeLiveSubscriptionConsumer<Arc<()>>>,
    wake: Arc<BridgeLiveSubscriptionWake>,
    owner: Weak<Mutex<WatchWindows>>,
    scope: ObservedWatchScope,
    clock: WorthQueryAdmissionClock,
    origin: Instant,
}

impl ObservedWatchRegistry {
    pub(super) fn open(
        &self,
        scope: ObservedWatchScope,
        clock: WorthQueryAdmissionClock,
        origin: Instant,
    ) -> Result<WorthQueryObservedSignalWatch, Denial> {
        let mut windows = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if windows.active >= MAXIMUM_WATCHES {
            return Err(Denial::WatchCapacityExceeded);
        }
        let wake = Arc::new(BridgeLiveSubscriptionWake::default());
        let consumer = windows
            .delivery
            .subscribe(scope, Some(wake.clone()), || {
                BridgeLivePublicationWindow::new(BridgeLiveSubscriptionOptions {
                    coalescing: DeliveryCoalescing::BoundedBatch(1),
                    backpressure: BackpressurePosture::DropOldest,
                })
            })
            .ok_or(Denial::WatchCapacityExceeded)?;
        windows.active += 1;
        Ok(WorthQueryObservedSignalWatch {
            consumer: Some(consumer),
            wake,
            owner: Arc::downgrade(&self.0),
            scope,
            clock,
            origin,
        })
    }

    pub(super) fn notify(&self, scope: ObservedWatchScope) {
        let window = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .delivery
            .dispatch_scope(&scope);
        if let Some(window) = window {
            window.publish(Arc::new(()), None);
        }
    }
}

impl WorthQueryObservedSignalWatch {
    pub fn generation(&self) -> u64 {
        self.wake.generation()
    }

    pub async fn changed_since(
        &self,
        generation: u64,
        deadline: Option<Duration>,
    ) -> Result<(), Denial> {
        let deadline = deadline
            .map(|after| {
                self.origin
                    .checked_add(after)
                    .ok_or(Denial::ClockUnavailable)
            })
            .transpose()?;
        let changed = self.wake.changed_since(generation);
        let mut changed = std::pin::pin!(changed);
        let mut registration = None;
        poll_fn(|context| {
            if changed.as_mut().poll(context).is_ready() {
                return Poll::Ready(Ok(()));
            }
            if let Some(due) = deadline {
                let now = self
                    .clock
                    .now_on_timeline()
                    .ok_or(Denial::ClockUnavailable)?;
                if now >= due {
                    return Poll::Ready(Ok(()));
                }
                drop(registration.take());
                registration = self
                    .clock
                    .register_controlled_deadline(due, context.waker())
                    .map_err(Denial::Deadline)?;
            }
            Poll::Pending
        })
        .await
    }
}

impl Drop for WorthQueryObservedSignalWatch {
    fn drop(&mut self) {
        drop(self.consumer.take());
        if let Some(owner) = self.owner.upgrade() {
            let window = {
                let mut windows = owner.lock().unwrap_or_else(PoisonError::into_inner);
                windows.active -= 1;
                windows.delivery.detach_unowned(&self.scope)
            };
            drop(window);
        }
    }
}
