//! What the reader asked for while a frame drew. Intents apply after the
//! frame, so drawing only ever reads the captured views.
use worth_query_host::facade::branches::CommitId;
use worth_query_host::facade::inspect::InspectCursor;
use worth_query_host::facade::world_management::RuntimeWorldPublicationCursor;

use crate::capture::branches::{DiffFilter, DiffMode};
use crate::capture::{TransactionFilter, TransactionRow};
use crate::state::{DevToolsState, DevToolsTab, DockSide, SchemaSubTab};

#[derive(Clone, Debug)]
pub(crate) enum Intent {
    Tab(DevToolsTab),
    Dock(DockSide),
    Close,
    Refresh,
    SelectEntity(String),
    DataFilter(String),
    FocusRecord(String, String),
    NextPage(InspectCursor),
    PreviousPage,
    SelectBranches { target: String, source: String },
    DiffMode(DiffMode),
    DiffFilter(DiffFilter),
    TogglePin(String),
    LoadOlderCommits,
    TimeTravel(CommitId),
    ReturnToLive,
    Filter(TransactionFilter),
    ClearWaterfall,
    Transaction(Option<TransactionRow>),
    SchemaFocus(String),
    SchemaSubTab(SchemaSubTab),
    JournalNext(RuntimeWorldPublicationCursor),
    JournalPrevious,
}

impl DevToolsState {
    pub(crate) fn apply(&mut self, intent: Intent) {
        match intent {
            Intent::Tab(tab) => self.tab = tab,
            Intent::Dock(side) => self.dock = side,
            Intent::Close => self.open = false,
            Intent::Refresh => self.mark_stale(),
            Intent::SelectEntity(entity) => self.select_entity(&entity),
            Intent::DataFilter(query) => self.set_data_filter(query),
            Intent::FocusRecord(entity, key) => self.focus_record(&entity, &key),
            Intent::NextPage(cursor) => self.next_page(cursor),
            Intent::PreviousPage => self.previous_page(),
            Intent::SelectBranches { target, source } => self.select_branches(&target, &source),
            Intent::DiffMode(mode) => self.set_diff_mode(mode),
            Intent::DiffFilter(filter) => self.set_diff_filter(filter),
            Intent::TogglePin(branch) => self.toggle_pin(&branch),
            Intent::LoadOlderCommits => self.load_older_commits(),
            Intent::TimeTravel(commit) => {
                self.time_travel(commit);
                self.tab = DevToolsTab::Data;
            }
            Intent::ReturnToLive => self.return_to_live(),
            Intent::Filter(filter) => self.selection_mut().filter = filter,
            Intent::ClearWaterfall => self.clear_waterfall(),
            Intent::Transaction(seq) => self.inspect_transaction(seq),
            Intent::SchemaFocus(name) => self.focus_schema(&name),
            Intent::SchemaSubTab(subtab) => self.selection_mut().schema_subtab = subtab,
            Intent::JournalNext(cursor) => {
                self.selection_mut().journal.push(cursor);
                self.mark_stale();
            }
            Intent::JournalPrevious => {
                self.selection_mut().journal.pop();
                self.mark_stale();
            }
        }
    }
}
