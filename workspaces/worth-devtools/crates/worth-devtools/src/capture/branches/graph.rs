//! The multi-lane commit graph: bounded ancestries of the branches on show,
//! deduplicated by commit ordinal into one newest-first topology where the
//! serving branch owns lane 0 and every other branch its own lane.
//!
//! A branch's ancestry holds the commits the Home retains since the branch
//! began; retirement splices unprotected commits out. So a commit's drawn
//! mainline parent is the next commit its branch's walk reached, and a
//! branch walked to its start joins its merge base with the serving branch.
use std::collections::BTreeMap;

use worth_query_host::facade::branches::CommitId;

use super::dto::HistoryCommitRow;

/// A branch head shown on the commit it points at.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BranchTipBadge {
    pub name: String,
    pub revision: u64,
    pub serving: bool,
    pub protected: bool,
    /// The lane the branch owns, which colors its pill.
    pub lane: usize,
}

/// One branch's bounded ancestry, newest first, and where it joins lane 0.
#[derive(Clone, Debug)]
pub struct LaneHistory {
    pub tip: BranchTipBadge,
    pub commits: Vec<HistoryCommitRow>,
    /// The walk reached the branch's start, or retired history: nothing
    /// older can be loaded.
    pub complete: bool,
    /// The newest merge base with the serving branch; none for lane 0.
    pub base: Option<CommitId>,
}

/// One commit of the graph.
#[derive(Clone, Debug)]
pub struct GraphCommitRow {
    /// The handle As-Of time travel reads at.
    pub commit: CommitId,
    pub ordinal: u64,
    /// Unknown for a merge base no loaded walk reached.
    pub generation: Option<u64>,
    /// The drawn mainline parent first, then a merged source.
    pub parents: Vec<u64>,
    /// Lane 0 when the serving branch reaches it, else the first lane that does.
    pub lane: usize,
    pub branch_tips: Vec<BranchTipBadge>,
    /// Another lane's branch forked off here.
    pub is_fork_base: bool,
}

/// The unified topology, newest commit first.
#[derive(Clone, Debug, Default)]
pub struct BranchGraph {
    pub rows: Vec<GraphCommitRow>,
    /// Every branch drawn, by lane.
    pub lanes: Vec<BranchTipBadge>,
    /// Some lane has commits older than the loaded window.
    pub has_older: bool,
}

impl BranchGraph {
    /// The row of the commit numbered `ordinal`, when it was captured.
    pub fn row_of(&self, ordinal: u64) -> Option<usize> {
        self.rows.binary_search_by(|row| ordinal.cmp(&row.ordinal)).ok()
    }

    /// The lane `branch` owns.
    pub fn lane_of(&self, branch: &str) -> Option<usize> {
        self.lanes.iter().find(|tip| tip.name == branch).map(|tip| tip.lane)
    }
}

type Rows = BTreeMap<u64, GraphCommitRow>;

/// Folds lane histories, given lane by lane, into one graph. Lane `i` is the
/// `i`th history, so the serving branch's history comes first.
pub fn build_graph(histories: Vec<LaneHistory>) -> BranchGraph {
    let mut by_ordinal = Rows::new();
    let mut lanes = Vec::with_capacity(histories.len());
    for (lane, history) in histories.into_iter().enumerate() {
        let tip = BranchTipBadge { lane, ..history.tip.clone() };
        add_lane(&mut by_ordinal, &history, lane);
        let head = history.commits.first().map(|c| c.ordinal).or(history.base.map(|b| b.ordinal()));
        if let Some(row) = head.and_then(|head| by_ordinal.get_mut(&head)) {
            row.branch_tips.push(tip.clone());
        }
        lanes.push(tip);
    }
    let mut rows: Vec<GraphCommitRow> = by_ordinal.into_values().rev().collect();
    mark_fork_bases(&mut rows);
    BranchGraph { rows, lanes, has_older: false }
}

fn add_lane(rows: &mut Rows, history: &LaneHistory, lane: usize) {
    let commits = &history.commits;
    for (index, commit) in commits.iter().enumerate() {
        let next = commits.get(index + 1).map(|c| c.ordinal);
        let joined = history.complete.then_some(history.base).flatten().map(|b| b.ordinal());
        let mainline = next.or(joined.filter(|base| *base < commit.ordinal));
        let parents = match mainline {
            Some(parent) => std::iter::once(parent).chain(commit.parents.get(1).copied()).collect(),
            None => commit.parents.clone(),
        };
        rows.entry(commit.ordinal).or_insert_with(|| GraphCommitRow {
            commit: commit.commit_id,
            ordinal: commit.ordinal,
            generation: Some(commit.generation),
            parents,
            lane,
            branch_tips: Vec::new(),
            is_fork_base: false,
        });
    }
    if let Some(base) = history.base {
        // A merge base no walk reached is still drawn, on the serving lane.
        rows.entry(base.ordinal()).or_insert_with(|| GraphCommitRow {
            commit: base,
            ordinal: base.ordinal(),
            generation: None,
            parents: Vec::new(),
            lane: 0,
            branch_tips: Vec::new(),
            is_fork_base: false,
        });
    }
}

/// A fork base is a commit another lane's branch grew from: its mainline
/// parent, or the head of a branch cut there with no commit of its own.
fn mark_fork_bases(rows: &mut [GraphCommitRow]) {
    let forked: Vec<u64> = rows
        .iter()
        .filter_map(|row| row.parents.first().map(|parent| (row.lane, *parent)))
        .filter(|(lane, parent)| lane_at(rows, *parent).is_some_and(|at| at != *lane))
        .map(|(_, parent)| parent)
        .collect();
    for row in rows.iter_mut() {
        let cut_here = row.branch_tips.iter().any(|tip| tip.lane != row.lane);
        row.is_fork_base = cut_here || forked.contains(&row.ordinal);
    }
}

fn lane_at(rows: &[GraphCommitRow], ordinal: u64) -> Option<usize> {
    let index = rows.binary_search_by(|row| ordinal.cmp(&row.ordinal)).ok()?;
    Some(rows[index].lane)
}
