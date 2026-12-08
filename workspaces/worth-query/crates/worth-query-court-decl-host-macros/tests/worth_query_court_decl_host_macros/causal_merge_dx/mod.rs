//! A merge carries what authors wrote and derives again only the outputs whose
//! reads it moved, on Memory and Directory Homes.
mod archive_court;
mod atomic_merge_court;
mod cold_batch_court;
mod creation;
pub(crate) mod custody_journey;
mod footprint_feature;
mod frame_dependency;
mod fresh_index_installation_court;
mod fresh_measure;
mod fresh_merge_court;
mod fresh_recomputation_court;
mod impact_court;
mod keyed_court;
mod large_coupled_output_court;
mod measure;
mod merge_court;
mod merge_visibility_court;
mod patch_court;
mod placement_edit;
mod prerequisite_court;
mod program;
mod published_outcome_court;
mod recovery_court;
mod resize;
mod schema;
mod scoped_court;
mod settled_gauge;
mod settled_upstream_court;
mod settlement_publication_court;
mod sizing;
mod spatial_settlement_court;

use std::path::{Path, PathBuf};

use program::{PartHome, PartProgram};
use schema::{PartSchema, PartView, ReadFootprint, ReadPart};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    application_entry::WorthQueryApplicationOutputDemandProgress as Progress,
    primary_graph::{HandlerExecutionDenial, HandlerFailure, WorthQueryOperationBodyDenial},
    WorthQueryHomeCloseOptions, WorthQueryHostSession,
};

type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;
type Session<'home> = WorthQueryHostSession<'home, PartSchema, PartProgram>;

fn execution(cause: impl std::error::Error + Send + Sync + 'static) -> Failure {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

struct Workshop {
    home: PartHome,
    clock: WorthQueryAdmissionClock,
}

impl Workshop {
    /// A Memory Home, or a Directory Home over `directory`.
    fn open(directory: Option<&Path>) -> Self {
        let clock = WorthQueryAdmissionClock::system();
        let home = program::open(directory, &clock);
        Self { home, clock }
    }

    fn session(&self) -> Session<'_> {
        self.home
            .local_session(program::local_owner(), &self.clock)
            .expect("the owner opens a local session")
    }

    /// A principal that may not read the branches.
    fn visitor(&self) -> Session<'_> {
        self.home
            .local_session(program::local_visitor(), &self.clock)
            .expect("the visitor opens a local session")
    }

    fn close(self) {
        self.home
            .close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .expect("the workshop closes")
            .reclaim();
    }
}

/// Settles a part's footprint on the session's branch and reports how many
/// producer runs that took.
#[track_caller]
fn measure(workshop: &Workshop, session: &Session<'_>, part: u64) -> usize {
    let mut demand = session
        .request(&session.fresh_scope())
        .demand(measure::FootprintDemand(part))
        .start_in_program::<PartProgram, program::FootprintGraph>(workshop.home.runtime())
        .expect("the footprint demand is admitted")
        .into_continuation();
    let contacts = (0..16)
        .find_map(
            |_| match session.compute().advance_demand(&mut demand).unwrap() {
                Progress::Settled(settled) => Some(settled.producer_contacts_in_this_demand()),
                Progress::Progressed | Progress::Pending => None,
            },
        )
        .expect("the footprint demand settles");
    demand.close();
    contacts
}

fn part(session: &Session<'_>, part: u64) -> PartView {
    let mut rows = session.query(ReadPart { part }).expect("the part reads");
    rows.pop().expect("the part exists")
}

fn footprint(session: &Session<'_>, part: u64) -> Option<u64> {
    let mut rows = session
        .query(ReadFootprint { part })
        .expect("the footprint reads");
    rows.pop().map(|row| row.area)
}

/// Every footprint is what measuring its part from scratch gives.
fn assert_fresh(session: &Session<'_>) {
    for id in program::PART_IDS {
        let held = part(session, id);
        assert_eq!(footprint(session, id), Some(held.width * held.depth));
    }
}

pub(crate) fn temp_home(label: &str) -> PathBuf {
    let mut path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("parts-{label}"));
    path.set_extension(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&path);
    path
}
