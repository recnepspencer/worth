//! The diff pane under the toolbar: the page of hunk cards the filter
//! shows for the Merge Preview or the Raw Diff, or a clean empty state.
use spenstar_ui::feedback::Tone;
use spenstar_ui::egui::Ui;

use super::super::widgets::{badge, muted, notice};
use super::graph::lane_color;
use super::hunks::card;
use super::rows::Sides;
use crate::capture::branches::{BranchesDetail, DiffMode, FilteredHunks};

pub(super) fn draw(ui: &mut Ui, detail: &BranchesDetail, shown: &FilteredHunks<'_>) {
    let (Some(target), Some(source)) = (detail.target.as_deref(), detail.source.as_deref()) else {
        return muted(ui, "Pick two different branches to compare them.");
    };
    if target == source {
        return muted(ui, "Target and source are the same branch: pick another source to compare.");
    }
    let refused = match detail.mode {
        DiffMode::MergePreview => detail.preview.as_ref().and_then(|p| p.as_ref().err()),
        DiffMode::RawDiff => detail.raw.as_ref().and_then(|r| r.as_ref().err()),
    };
    if let Some(denial) = refused {
        let title = match detail.mode {
            DiffMode::MergePreview => "PREVIEW REFUSED",
            DiffMode::RawDiff => "DIFF REFUSED",
        };
        return notice(ui, title, Tone::Danger, denial);
    }
    if detail.preview.as_ref().is_some_and(|p| p.as_ref().is_ok_and(|p| p.already_current)) {
        return badge(ui, &format!("✓ {target} already contains {source}: nothing to merge"), Tone::Success);
    }
    if detail.hunks.is_empty() {
        return muted(ui, format!("No net differences between {target} and {source}."));
    }
    if shown.page.is_empty() {
        return muted(ui, "No records match this filter.");
    }
    let lane = |name: &str, fallback| {
        let graph = detail.graph.as_ref().ok();
        lane_color(graph.and_then(|g| g.lane_of(name)).unwrap_or(fallback))
    };
    let sides = Sides {
        target,
        source,
        target_color: lane(target, 0),
        source_color: lane(source, 1),
        raw: detail.mode == DiffMode::RawDiff,
    };
    for hunk in &shown.page {
        card(ui, hunk, &sides);
    }
}
