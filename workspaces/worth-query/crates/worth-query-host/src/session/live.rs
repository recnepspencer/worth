//! Live reads use the Session's branch, current principal, funding and delivery policy.

use std::sync::{Arc, Weak};

use super::WorthQueryHostSession;
use crate::application_home::owned_holds::OwnedRuntimeHolds;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::product::WorthQueryProductBranch;

mod clock;
mod observation;
pub use clock::{SessionLiveCause, SessionLiveClock, SessionLiveClockDenial};
pub use observation::SessionLiveObservation;

/// The Home and branch that opened a live handle, without keeping the Home open.
pub(super) struct LiveSessionAffinity {
    home: Weak<OwnedRuntimeHolds>,
    branch: WorthQueryProductBranch,
}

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
