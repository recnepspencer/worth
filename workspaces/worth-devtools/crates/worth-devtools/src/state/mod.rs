//! What the dock keeps across frames: which tab and side it shows, its live
//! subscriptions, the principal it last captured for, the captured views and
//! the reader's selection. It never borrows the Home: every subscription is
//! an owned guard, so the Home can retire while DevTools is docked.
mod branches;
mod live;
mod principal;
mod refresh;
mod selection;

use worth_query_host::facade::branches::CommitId;
use worth_query_host::facade::inspect::InspectCursor;
use worth_query_host::facade::product::WorthQueryProductBranch;
use worth_query_host::{Home, InstallableProgram, Session};

use crate::capture::{Captured, TransactionRow, Waterfall};

pub(crate) use live::Live;
pub(crate) use principal::PrincipalKey;
pub(crate) use selection::{SchemaSubTab, Selection};

/// Shown where the Transaction Waterfall would be when the session lacks
/// whole-product read authority.
pub const WATERFALL_NOTICE: &str = "Whole-product operator authority (ReadBranches) required to inspect cross-branch transactions";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DevToolsTab {
    #[default]
    Schema,
    Data,
    Branches,
    Transactions,
    Indexes,
    Auth,
    Storage,
}

impl DevToolsTab {
    pub const ALL: [Self; 7] = [
        Self::Schema,
        Self::Data,
        Self::Branches,
        Self::Transactions,
        Self::Indexes,
        Self::Auth,
        Self::Storage,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Schema => "Schema",
            Self::Data => "Data",
            Self::Branches => "Branches",
            Self::Transactions => "Transactions",
            Self::Indexes => "Indexes",
            Self::Auth => "Auth",
            Self::Storage => "Storage",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DockSide {
    #[default]
    Bottom,
    Right,
}

/// The dock's state; the app owns one and keeps it across frames.
#[derive(Default)]
pub struct DevToolsState {
    pub open: bool,
    pub tab: DevToolsTab,
    pub dock: DockSide,
    /// The share of the window the dock opens at; `None` opens a bottom
    /// dock at 55% of the height and a right dock at 45% of the width.
    pub dock_share: Option<f32>,
    pub(crate) live: Option<Live>,
    pub(crate) principal: Option<PrincipalKey>,
    /// The branch the views were captured on.
    pub(crate) branch: Option<WorthQueryProductBranch>,
    pub(crate) selection: Selection,
    pub(crate) captured: Option<Captured>,
    pub(crate) waterfall: Waterfall,
    /// The reader changed a selection that needs a fresh capture.
    pub(crate) stale: bool,
}

impl DevToolsState {
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    /// The views of the last refresh, or none before the first.
    pub fn captured(&self) -> Option<&Captured> {
        self.captured.as_ref()
    }

    /// The transactions the tap reported while the session could read them.
    pub fn waterfall(&self) -> &Waterfall {
        &self.waterfall
    }

    pub fn is_attached(&self) -> bool {
        self.live.is_some()
    }

    /// Whether the subscriptions watch `home` itself: not a Home it
    /// replaced, nor the same directory before a reopen.
    pub fn is_attached_to<P: InstallableProgram>(&self, home: &Home<P>) -> bool {
        self.live.as_ref().is_some_and(|live| live.watches(home))
    }

    /// A commit, transaction or catalog change arrived since the last refresh.
    pub fn is_dirty(&self) -> bool {
        self.live.as_ref().is_some_and(Live::is_dirty)
    }

    /// Whether the next frame should capture again for `session`: a
    /// selection or commit changed, or the views belong to another principal
    /// or branch.
    pub fn needs_refresh<P: InstallableProgram>(&self, session: &Session<'_, P>) -> bool {
        self.stale
            || self.captured.is_none()
            || self.is_dirty()
            || self.principal.as_ref() != Some(&PrincipalKey::of(session))
            || self.branch != Some(session.branch())
    }

    /// Shows `entity` in the Data tab from its first page.
    pub fn select_entity(&mut self, entity: &str) {
        self.selection.pick_entity(entity);
        self.stale = true;
    }

    /// Centers the 1-hop ego-graph on the record of `entity` keyed `key`.
    pub fn focus_record(&mut self, entity: &str, key: &str) {
        self.selection.focus = Some((entity.to_owned(), key.to_owned()));
        self.stale = true;
    }

    pub fn next_page(&mut self, cursor: InspectCursor) {
        self.selection.cursors.push(cursor);
        self.stale = true;
    }

    pub fn previous_page(&mut self) {
        self.selection.cursors.pop();
        self.stale = true;
    }

    /// Reads Data and the ego-graph as of a recorded commit of the session's branch.
    pub fn time_travel(&mut self, commit: CommitId) {
        self.selection.time_travel = Some(commit);
        self.selection.cursors.clear();
        self.stale = true;
    }

    pub fn return_to_live(&mut self) {
        self.selection.time_travel = None;
        self.selection.cursors.clear();
        self.stale = true;
    }

    /// Shows `entity`'s declaration in the Schema tab's inspector.
    pub fn focus_schema(&mut self, entity: &str) {
        self.selection.schema_focus = Some(entity.to_owned());
    }

    /// Opens the Transactions drawer on `row`, committed or refused, or closes it.
    pub fn inspect_transaction(&mut self, row: Option<TransactionRow>) {
        self.selection.transaction = row;
    }

    /// Clears displayed waterfall entries while keeping `latest_seq` monotonic.
    pub fn clear_waterfall(&mut self) {
        self.waterfall.clear();
        self.selection.transaction = None;
    }

    /// Updates the client-side Data Explorer row filter.
    pub fn set_data_filter(&mut self, query: impl Into<String>) {
        self.selection.data_filter = query.into();
    }

    pub fn data_filter(&self) -> &str {
        &self.selection.data_filter
    }

    pub(crate) fn mark_stale(&mut self) {
        self.stale = true;
    }

    pub(crate) fn selection_mut(&mut self) -> &mut Selection {
        &mut self.selection
    }

    pub(crate) fn selection(&self) -> &Selection {
        &self.selection
    }
}
