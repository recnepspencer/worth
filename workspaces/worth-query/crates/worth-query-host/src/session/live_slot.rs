//! Where a typed live subscription keeps its open native subscription:
//! borrowed beside its Home, or held by an owned subscription that the Home
//! releases (closes) when it closes.
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use worth_query_declaration::facade::{
    application_query::ApplicationQueryIntent, application_schema::ApplicationSchema,
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationProjection, WorthQueryCommittedProductPublication,
};
use worth_query_publication::facade::application_entry::WorthQueryApplicationWholeResultLiveSubscription as Native;

use super::{QueryMarker, QueryRow};
use crate::application_home::owned_holds::{OwnedRuntimeHold, OwnedRuntimeHolds};

pub(super) enum LiveSlot<'home, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
    QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
{
    Direct(Native<'home, Schema, Intent>),
    Held(Arc<HeldLive<Schema, Intent>>),
}

/// An owned subscription's native subscription, `None` once released.
pub(super) struct HeldLive<Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
    QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
{
    state: Mutex<LiveLeaseState<Schema, Intent>>,
}

struct LiveLeaseState<Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
    QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
{
    native: Option<Native<'static, Schema, Intent>>,
    publication: Option<WorthQueryCommittedProductPublication>,
    suspended: bool,
}

impl<Schema, Intent> HeldLive<Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
    QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
{
    /// Owns the live lease and registers a weak release handoff with each owner.
    pub(super) fn new<'owner>(
        native: Native<'static, Schema, Intent>,
        owners: impl Iterator<Item = &'owner OwnedRuntimeHolds>,
    ) -> Arc<Self>
    where
        Self: Send + Sync,
    {
        let held = Arc::new(Self {
            state: Mutex::new(LiveLeaseState {
                native: Some(native),
                publication: None,
                suspended: false,
            }),
        });
        let hold: Arc<dyn OwnedRuntimeHold + Send + Sync> = held.clone();
        for owner in owners {
            owner.register_shared(Arc::downgrade(&hold));
        }
        held
    }

    fn lock(&self) -> MutexGuard<'_, LiveLeaseState<Schema, Intent>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn lend<R>(
        &self,
        poll: impl FnOnce(&mut Native<'static, Schema, Intent>) -> R,
    ) -> Option<R> {
        self.lock().native.as_mut().map(poll)
    }

    pub(super) fn is_released(&self) -> bool {
        self.lock().native.is_none()
    }

    pub(super) fn set_publication(
        &self,
        publication: Option<WorthQueryCommittedProductPublication>,
    ) {
        let mut state = self.lock();
        if state.native.is_some() {
            state.publication = publication;
            state.suspended = false;
        }
    }

    pub(super) fn publication(&self) -> Option<WorthQueryCommittedProductPublication> {
        let mut state = self.lock();
        state.resume_publication();
        state.publication.clone()
    }

    pub(super) fn take_native(&self) -> Option<Native<'static, Schema, Intent>> {
        let mut state = self.lock();
        state.publication.take();
        state.native.take()
    }

    pub(super) fn release_native(&self) {
        if let Some(native) = self.take_native() {
            let _ = native.close();
        }
    }
}

impl<Schema, Intent> OwnedRuntimeHold for HeldLive<Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
    QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
{
    fn suspend_publication(&self) {
        if let Ok(mut state) = self.state.try_lock() {
            state.suspend_publication();
        }
    }

    fn resume_publication(&self) {
        if let Ok(mut state) = self.state.try_lock() {
            state.resume_publication();
        }
    }

    fn release(&self) {
        self.release_native();
    }
}

impl<Schema, Intent> LiveLeaseState<Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
    QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
{
    fn suspend_publication(&mut self) {
        if !self.suspended
            && let (Some(native), Some(publication)) = (&self.native, &mut self.publication)
        {
            self.suspended = native.suspend_publication(publication);
        }
    }

    fn resume_publication(&mut self) {
        if self.suspended
            && let (Some(native), Some(publication)) = (&self.native, &mut self.publication)
        {
            self.suspended = !native.resume_publication(publication);
        }
    }
}
