//! One read-only snapshot of a Home's storage: where it lives, what its media
//! did, what it retains and how many frontier pins protect roots.

use std::num::NonZeroUsize;

use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::application_home_integration::{
    WorthQueryRetainedStorageDiagnostics, WorthQueryRetainedStorageDiagnosticsDenial as Denial,
};

use crate::application_home::storage::{HomeFrontierPins, MediaCounterSnapshot};
use crate::application_home::{fresh_preview_scope, WorthQueryApplicationHome};

const PIN_PAGE: NonZeroUsize = match NonZeroUsize::new(256) {
    Some(page) => page,
    None => NonZeroUsize::MIN,
};

/// A Home's storage at one admitted moment. Grants no authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HomeStorageHealth {
    /// The backing directory of a Directory Home; `None` for a Memory Home.
    pub directory_path: Option<std::path::PathBuf>,
    /// Store media counters of a Directory Home; `None` for a Memory Home.
    pub media: Option<MediaCounterSnapshot>,
    pub retained: WorthQueryRetainedStorageDiagnostics,
    /// Pins still protecting roots when the snapshot was taken.
    pub active_frontier_pins: usize,
}

pub(super) fn capture<Schema: ApplicationSchema, Program>(
    home: &WorthQueryApplicationHome<Schema, Program>,
) -> Result<HomeStorageHealth, Denial> {
    let graph = home.graph_runtime();
    let scope = fresh_preview_scope(graph.runtime_clock().admission_clock());
    let storage = home.storage();
    let pins = storage.frontier_pins();
    let (retained, active_frontier_pins) = graph
        .with_application_advancement(&scope, |phase| {
            let retained = graph.inspect_retained_storage(&phase)?;
            let execution = phase
                .checked_execution_request_for(graph.product_runtime())
                .map_err(Denial::Advancement)?;
            let pins = pins
                .as_ref()
                .map_or(Ok(0), |pins| count(pins, &execution))?;
            Ok((retained, pins))
        })
        .map_err(Denial::Advancement)??;
    Ok(HomeStorageHealth {
        directory_path: home.directory_path().map(std::path::Path::to_path_buf),
        media: storage
            .media_counter_observer()
            .map(|observer| observer.snapshot()),
        retained,
        active_frontier_pins,
    })
}

fn count(
    pins: &HomeFrontierPins<'_>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<usize, Denial> {
    let mut total = 0;
    let mut after = None;
    loop {
        let page = pins
            .list(execution, after, PIN_PAGE)
            .map_err(|_| Denial::InventoryUnavailable)?;
        total += page.pins().len();
        match page.next_after() {
            Some(next) => after = Some(next),
            None => return Ok(total),
        }
    }
}
