//! Live reads use the Session's branch, current principal, funding and delivery policy.

use super::WorthQueryHostSession;
use worth_query_declaration::facade::application_schema::ApplicationSchema;

mod clock;
mod observation;
pub use clock::{SessionLiveCause, SessionLiveClock, SessionLiveClockDenial};
pub use observation::SessionLiveObservation;

pub struct SessionLive<'call, 'home, Schema: ApplicationSchema, Program> {
    pub(super) session: &'call WorthQueryHostSession<'home, Schema, Program>,
}

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    pub fn live(&self) -> SessionLive<'_, 'home, Schema, Program> {
        SessionLive { session: self }
    }
}
