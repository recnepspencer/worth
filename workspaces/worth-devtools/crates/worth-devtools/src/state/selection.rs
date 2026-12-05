//! The reader's picks. Branch picks, pinned graph lanes, the loaded commit
//! window, the diff filter, the followed review and a time-travel commit
//! came from whole-product branch reads, so the S8 gate forgets them.
use std::collections::BTreeSet;

use worth_query_host::facade::branches::{CommitId, MergeReviewId};
use worth_query_host::facade::inspect::InspectCursor;
use worth_query_host::facade::world_management::RuntimeWorldPublicationCursor;

use crate::capture::branches::{DiffFilter, DiffMode};
use crate::capture::{TransactionFilter, TransactionRow};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum SchemaSubTab {
    #[default]
    Fields,
    Impact,
    RulesAndIndexes,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Selection {
    /// The entity the Data tab pages through.
    pub entity: Option<String>,
    /// Client-side substring filter over the current Data page.
    pub data_filter: String,
    /// Cursors of the pages before the shown one; empty on the first page.
    pub cursors: Vec<InspectCursor>,
    /// The record the ego-graph centers on: entity and key.
    pub focus: Option<(String, String)>,
    pub time_travel: Option<CommitId>,
    pub target: Option<String>,
    pub source: Option<String>,
    pub review: Option<MergeReviewId>,
    /// Branches the reader pinned onto the commit graph beside the serving
    /// branch and the compared pair.
    pub pinned: BTreeSet<String>,
    /// Extra pages of commits each graph lane loads.
    pub graph_pages: usize,
    pub diff_mode: DiffMode,
    pub diff_filter: DiffFilter,
    /// Cursors of the publication journal pages before the shown one.
    pub journal: Vec<RuntimeWorldPublicationCursor>,
    pub schema_focus: Option<String>,
    pub schema_subtab: SchemaSubTab,
    pub filter: TransactionFilter,
    pub transaction: Option<TransactionRow>,
}

impl Selection {
    pub fn pick_entity(&mut self, entity: &str) {
        self.entity = Some(entity.to_owned());
        self.data_filter.clear();
        self.cursors.clear();
        self.focus = None;
    }

    /// Forgets every pick a whole-product branch read produced.
    pub fn forget_branches(&mut self) {
        self.target = None;
        self.source = None;
        self.review = None;
        self.time_travel = None;
        self.journal.clear();
        self.transaction = None;
        self.pinned.clear();
        self.graph_pages = 0;
        self.diff_mode = DiffMode::default();
        self.diff_filter = DiffFilter::default();
    }
}
