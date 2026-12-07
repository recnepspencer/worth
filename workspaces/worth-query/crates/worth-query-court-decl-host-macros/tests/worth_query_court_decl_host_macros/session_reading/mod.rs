//! Readings a session executes: bodies, their faces and which bodies touch.
mod branch_signal_disclosure;
mod courts;
mod derived_graph;
mod disclosure_courts;
mod live_branch;
mod memo_footprint;
mod merge_court;
mod parallel_snapshot;
mod performed_snapshot;
pub(super) mod program;
pub(super) mod readings;
pub(super) mod schema;
mod snapshot_court;
mod touch_report;

use std::time::Duration;

use program::{BodyHome, BodyProgram};
use readings::Probe;
use schema::{BodySchema, Edit, Verb};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock, WorthQueryHostSession,
    WorthQueryOwnedSession,
};

/// How long a court waits for work that must not be blocked.
const PROMPTLY: Duration = Duration::from_secs(20);

struct Studio {
    home: BodyHome,
    clock: WorthQueryAdmissionClock,
    probe: Probe,
}

impl Studio {
    fn open() -> Self {
        let clock = WorthQueryAdmissionClock::system();
        let probe = Probe::default();
        let home = program::open(&clock, &probe, false).expect("the body Home opens");
        Self { home, clock, probe }
    }

    fn session(&self) -> WorthQueryHostSession<'_, BodySchema, BodyProgram> {
        self.session_of(program::OWNERS[0])
    }

    fn session_of(&self, owner: u64) -> WorthQueryHostSession<'_, BodySchema, BodyProgram> {
        self.home
            .local_session(program::local(owner), &self.clock)
            .expect("the principal opens a local session")
    }

    fn owned(&self) -> WorthQueryOwnedSession<BodySchema, BodyProgram> {
        self.session().into_owned()
    }

    fn edit(&self, body: u64, verb: Verb) {
        self.session()
            .run(Edit { body, verb })
            .expect("the owner edits a body");
    }
}
pub(super) mod branch_signal_parity;
