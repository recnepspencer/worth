//! Branches: the catalog with protection, the visible branches' commits as
//! one multi-lane graph, a 3-way semantic merge preview or a raw 2-branch
//! diff, and a followed durable review, read through public Semantic Git
//! only. Captured only for a session that may read the whole product;
//! everyone else sees it withheld.
mod catalog;
mod dto;
mod graph;
mod history;
mod hunk_filter;
mod hunks;
mod review;
mod summary;
mod values;

use worth_query_host::{Home, InstallableProgram, Session};

pub use catalog::{find_branch, list_branches, preview_merge, raw_diff, rows};
pub use dto::*;
pub use graph::{build_graph, BranchGraph, BranchTipBadge, GraphCommitRow, LaneHistory};
pub use history::{
    branch_graph, branch_history, commit_limit, graph_of, tip_of, COMMIT_CAP, COMMIT_PAGE,
};
pub use hunk_filter::{filter_hunks, DiffFilter, FilteredHunks, HUNK_PAGE};
pub use hunks::{preview_hunks, raw_hunks, EntityHunk, HunkLine};
pub use summary::{branch_info, fold_changes, summarize_preview};
pub use values::{
    conflict_card, conflict_detail, conflict_kind_label, entity_label, fmt_value, format_denial,
    hex_digest, policy_badge, value_as_i64,
};

use crate::state::Selection;

#[derive(Clone, Debug)]
pub enum BranchesView {
    /// The session may not read branches: nothing was read or kept.
    Withheld,
    Shown(Box<BranchesDetail>),
}

impl BranchesView {
    pub(crate) const fn withheld() -> Self {
        Self::Withheld
    }

    pub fn shown(&self) -> Option<&BranchesDetail> {
        match self {
            Self::Shown(detail) => Some(detail),
            Self::Withheld => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct BranchesDetail {
    /// The branch the session reads and writes.
    pub serving: Result<String, String>,
    pub branches: Result<Vec<BranchRow>, String>,
    pub target: Option<String>,
    pub source: Option<String>,
    /// The visible branches' bounded ancestries as one graph, newest first:
    /// the serving branch, the compared pair and the pinned branches.
    pub graph: Result<BranchGraph, String>,
    /// One hunk per changed record of the comparison the mode shows.
    pub hunks: Vec<EntityHunk>,
    pub mode: DiffMode,
    /// The 3-way merge preview, read in [`DiffMode::MergePreview`].
    pub preview: Option<Result<MergePreviewView, String>>,
    /// The raw 2-branch diff, read in [`DiffMode::RawDiff`].
    pub raw: Option<Result<RawDiffView, String>>,
    pub review: Option<Result<ReviewView, String>>,
}

pub(crate) fn capture<P: InstallableProgram>(
    home: &Home<P>,
    session: &Session<'_, P>,
    selection: &mut Selection,
) -> BranchesView {
    let serving = session
        .branches()
        .observe(session.branch())
        .map(|entry| entry.name().to_owned())
        .map_err(format_denial);
    let branches = catalog::rows(session);
    admit_picks(selection, branches.as_deref().unwrap_or_default(), serving.as_ref().ok());
    let (preview, raw) = compare(session, selection);
    let graph = match &branches {
        Ok(rows) => {
            let limit = history::commit_limit(selection.graph_pages);
            history::branch_graph(home, session, &lane_rows(rows, selection), limit)
        }
        Err(denial) => Err(denial.clone()),
    };
    let hunks = match (&preview, &raw) {
        (Some(Ok(preview)), _) => preview_hunks(preview),
        (_, Some(Ok(raw))) => raw_hunks(raw),
        _ => Vec::new(),
    };
    BranchesView::Shown(Box::new(BranchesDetail {
        target: selection.target.clone(),
        source: selection.source.clone(),
        review: selection.review.map(|id| review::review(session, id)),
        mode: selection.diff_mode,
        serving,
        branches,
        graph,
        hunks,
        preview,
        raw,
    }))
}

/// The branches the graph draws, lane by lane: the serving branch, then the
/// compared target and source, then every pinned branch, each once.
fn lane_rows<'a>(rows: &'a [BranchRow], selection: &Selection) -> Vec<&'a BranchRow> {
    let serving = rows.iter().filter(|row| row.info.serving).map(|row| row.info.name.as_str());
    let picked = [selection.target.as_deref(), selection.source.as_deref()].into_iter().flatten();
    let pinned = selection.pinned.iter().map(String::as_str);
    let mut lanes: Vec<&BranchRow> = Vec::new();
    for name in serving.chain(picked).chain(pinned) {
        let row = rows.iter().find(|row| row.info.name == name);
        if let Some(row) = row.filter(|_| !lanes.iter().any(|lane| lane.info.name == name)) {
            lanes.push(row);
        }
    }
    lanes
}

type Compared = (Option<Result<MergePreviewView, String>>, Option<Result<RawDiffView, String>>);

/// Reads only the comparison the mode shows, for two different branches.
fn compare<P: InstallableProgram>(session: &Session<'_, P>, selection: &Selection) -> Compared {
    let (Some(target), Some(source)) = (&selection.target, &selection.source) else {
        return (None, None);
    };
    if target == source {
        return (None, None);
    }
    match selection.diff_mode {
        DiffMode::MergePreview => (Some(catalog::preview_merge(session, target, source)), None),
        DiffMode::RawDiff => (None, Some(catalog::raw_diff(session, target, source))),
    }
}

/// Keeps the compared pair and pinned branches to what the catalog lists:
/// the target defaults to the serving branch, the source to another one.
fn admit_picks(selection: &mut Selection, rows: &[BranchRow], serving: Option<&String>) {
    let names: Vec<&str> = rows.iter().map(|b| b.info.name.as_str()).collect();
    let other = names
        .iter()
        .find(|name| Some(**name) != serving.map(String::as_str))
        .map(|name| (*name).to_owned());
    admit(&mut selection.target, &names, serving);
    admit(&mut selection.source, &names, other.as_ref().or(serving));
    selection.pinned.retain(|name| names.contains(&name.as_str()));
}

/// Keeps a pick only while the catalog lists it, defaulting to `fallback`.
fn admit(pick: &mut Option<String>, names: &[&str], fallback: Option<&String>) {
    if pick.as_deref().is_some_and(|name| !names.contains(&name)) {
        *pick = None;
    }
    if pick.is_none() {
        *pick = fallback.filter(|name| names.contains(&name.as_str())).cloned();
    }
}
