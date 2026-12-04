//! Live reads use the Session's branch, current principal, funding and delivery policy.

#[cfg(feature = "schedules")]
use std::sync::{Arc, Weak};

use super::WorthQueryHostSession;
#[cfg(feature = "schedules")]
use crate::application_home::owned_holds::OwnedRuntimeHolds;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
#[cfg(feature = "schedules")]
use worth_query_execution::facade::product::WorthQueryProductBranch;

#[cfg(feature = "schedules")]
mod clock;
mod observation;
#[cfg(feature = "schedules")]
pub use clock::{SessionLiveCause, SessionLiveClock, SessionLiveClockDenial};
pub use observation::SessionLiveObservation;

/// The Home and branch that opened a live handle, without keeping the Home open.
#[cfg(feature = "schedules")]
pub(super) struct LiveSessionAffinity {
    home: Weak<OwnedRuntimeHolds>,
    branch: WorthQueryProductBranch,
}

#[cfg(feature = "schedules")]
impl LiveSessionAffinity {
    pub(super) fn of<Schema: ApplicationSchema, Program>(
        session: &WorthQueryHostSession<'_, Schema, Program>,
    ) -> Self {
        Self {
            home: Arc::downgrade(session.home.holds()),
            branch: session.branch(),
        }
    }

    pub(super) fn matches<Schema: ApplicationSchema, Program>(
        &self,
        session: &WorthQueryHostSession<'_, Schema, Program>,
    ) -> bool {
        self.branch == session.branch() && self.home.ptr_eq(&Arc::downgrade(session.home.holds()))
    }
}

pub struct SessionLive<'call, 'home, Schema: ApplicationSchema, Program> {
    pub(super) session: &'call WorthQueryHostSession<'home, Schema, Program>,
}

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    pub fn live(&self) -> SessionLive<'_, 'home, Schema, Program> {
        SessionLive { session: self }
    }
}
