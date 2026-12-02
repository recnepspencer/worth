//! The reader's branch picks: the compared pair, the diff mode and filter,
//! pinned graph lanes, the loaded commit window and the followed review.
use worth_query_host::facade::branches::MergeReviewId;

use super::DevToolsState;
use crate::capture::branches::{commit_limit, DiffFilter, DiffMode, COMMIT_CAP};

impl DevToolsState {
    /// Compares `source` into `target`; both join the commit graph. A new
    /// pair starts the diff filter afresh.
    pub fn select_branches(&mut self, target: &str, source: &str) {
        let pair = (Some(target), Some(source));
        if (self.selection.target.as_deref(), self.selection.source.as_deref()) != pair {
            self.selection.diff_filter = DiffFilter::default();
        }
        self.selection.target = Some(target.to_owned());
        self.selection.source = Some(source.to_owned());
        self.stale = true;
    }

    /// Shows the 3-way merge preview or the raw 2-branch diff. A raw diff
    /// has no conflicts, so entering it drops `Conflicts only`.
    pub fn set_diff_mode(&mut self, mode: DiffMode) {
        if self.selection.diff_mode != mode {
            self.selection.diff_mode = mode;
            self.selection.diff_filter.page = 0;
            if mode == DiffMode::RawDiff {
                self.selection.diff_filter.conflicts_only = false;
            }
            self.stale = true;
        }
    }

    /// Pins `branch` onto the commit graph, or unpins it.
    pub fn toggle_pin(&mut self, branch: &str) {
        if !self.selection.pinned.remove(branch) {
            self.selection.pinned.insert(branch.to_owned());
        }
        self.stale = true;
    }

    /// Loads one more page of older commits on every visible lane.
    pub fn load_older_commits(&mut self) {
        if commit_limit(self.selection.graph_pages) < COMMIT_CAP {
            self.selection.graph_pages += 1;
            self.stale = true;
        }
    }

    /// Narrows the diff pane; drawing reads it, nothing is captured again.
    pub fn set_diff_filter(&mut self, filter: DiffFilter) {
        self.selection.diff_filter = filter;
    }

    pub fn diff_filter(&self) -> &DiffFilter {
        &self.selection.diff_filter
    }

    /// Follows a durable merge review the app opened, by the number it keeps.
    /// Following the review already followed changes nothing, so an app may
    /// call this every frame.
    pub fn follow_review(&mut self, review: MergeReviewId) {
        if self.selection.review != Some(review) {
            self.selection.review = Some(review);
            self.stale = true;
        }
    }
}
