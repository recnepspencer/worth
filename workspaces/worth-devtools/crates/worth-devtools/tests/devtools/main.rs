//! WORTH DevTools docked on a sprint board: what each tab captures, how
//! commits wake it, what a principal or branch change forgets, following a
//! replaced or reopened Home, reading as of an earlier commit, retiring the
//! Home while docked, and drawing headless.
mod board;
mod branch_graph_court;
mod branch_switch_court;
mod home_replacement_court;
mod observability_court;
mod principal_gate_court;
mod refusal_court;
mod retire_court;
mod store_scrub_cli;
mod tabs_court;
mod time_travel_court;
mod ui_smoke_court;
mod ux_controls_court;
mod wake_court;

use std::time::{Duration, Instant};

use worth_devtools::capture::Captured;
use worth_devtools::DevToolsState;
use worth_query_host::facade::inspect::{DynamicEntityPage, DynamicFieldValue};

/// The views of the last refresh.
fn captured(state: &DevToolsState) -> &Captured {
    state.captured().expect("the dock captured")
}

/// The Data tab's page, which the principal was shown.
fn page(state: &DevToolsState) -> &DynamicEntityPage {
    let page = captured(state)
        .data
        .page
        .as_ref()
        .expect("an entity is selected");
    page.as_ref().expect("the page is shown")
}

/// The keys of the Data tab's page, in order.
fn keys(state: &DevToolsState) -> Vec<String> {
    page(state).rows.iter().map(|row| row.key.clone()).collect()
}

/// The value of `field` on the row keyed `key` of the Data tab's page.
fn field(state: &DevToolsState, key: &str, field: &str) -> Option<DynamicFieldValue> {
    let row = page(state).rows.iter().find(|row| row.key == key)?;
    row.fields
        .iter()
        .find(|((_, name), _)| name == field)
        .map(|(_, value)| value.clone())
}

/// Whether any row of the Data tab's page carries a column named `name`.
fn shows_column(state: &DevToolsState, name: &str) -> bool {
    page(state)
        .rows
        .iter()
        .flat_map(|row| row.fields.keys())
        .any(|(_, field)| field == name)
}

fn text(value: &str) -> DynamicFieldValue {
    DynamicFieldValue::Text(value.to_owned())
}

/// The branch the session serves, as the Branches tab names it.
fn serving(state: &DevToolsState) -> String {
    let detail = captured(state)
        .branches
        .shown()
        .expect("branches are shown");
    detail
        .serving
        .clone()
        .expect("the serving branch is observed")
}

/// Waits, boundedly, for a wake that arrives on another thread.
fn eventually(mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    done()
}
