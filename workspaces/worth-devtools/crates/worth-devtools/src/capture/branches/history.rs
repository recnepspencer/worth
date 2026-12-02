//! Bounded commit ancestries read through the Home's branch inventory: one
//! branch's DAG, or the visible branches' folded into the multi-lane graph
//! with each joined to its public merge base with the serving branch.
use std::num::NonZeroUsize;

use worth_query_host::facade::branches::{CommitId, RefSpec};
use worth_query_host::facade::world_management::InstalledProductBranches;
use worth_query_host::{Home, InstallableProgram, Session};

use super::catalog::find_branch;
use super::dto::{BranchRow, HistoryCommitRow};
use super::graph::{build_graph, BranchGraph, BranchTipBadge, LaneHistory};
use super::values::format_denial;

/// Commits each visible lane loads per page.
pub const COMMIT_PAGE: usize = 20;
/// The most commits a lane ever loads.
pub const COMMIT_CAP: usize = 200;

/// How many commits each lane loads after `pages` extra pages.
pub fn commit_limit(pages: usize) -> usize {
    COMMIT_PAGE.saturating_mul(pages.saturating_add(1)).min(COMMIT_CAP)
}

/// Up to `depth` retained commits of the branch's ancestry since it began,
/// merge commits with two parents.
pub fn branch_history<P: InstallableProgram>(
    home: &Home<P>,
    session: &Session<'_, P>,
    branch_name: &str,
    depth: usize,
) -> Result<Vec<HistoryCommitRow>, String> {
    let installed = inventory(home, session)?;
    Ok(trace(home, session, &installed, branch_name, depth)?.0)
}

/// The ancestries of exactly the branches on show, lane by lane, folded
/// into one graph: no other branch's history is walked.
pub fn branch_graph<P: InstallableProgram>(
    home: &Home<P>,
    session: &Session<'_, P>,
    lanes: &[&BranchRow],
    limit: usize,
) -> Result<BranchGraph, String> {
    graph_of(home, session, lanes.iter().map(|row| tip_of(row)).collect(), limit)
}

/// The graph of `tips`, the first being lane 0: each lane loads at most
/// `limit` commits, and every other lane is joined to its newest merge base
/// with lane 0.
pub fn graph_of<P: InstallableProgram>(
    home: &Home<P>,
    session: &Session<'_, P>,
    tips: Vec<BranchTipBadge>,
    limit: usize,
) -> Result<BranchGraph, String> {
    let Some(trunk) = tips.first().map(|tip| tip.name.clone()) else {
        return Ok(BranchGraph::default());
    };
    let installed = inventory(home, session)?;
    let mut has_older = false;
    let mut histories = Vec::with_capacity(tips.len());
    for tip in tips {
        let (commits, complete) = trace(home, session, &installed, &tip.name, limit)?;
        has_older |= !complete;
        let base = if tip.name == trunk { None } else { merge_base(session, &trunk, &tip.name)? };
        histories.push(LaneHistory { tip, commits, complete, base });
    }
    let mut graph = build_graph(histories);
    graph.has_older = has_older && limit < COMMIT_CAP;
    Ok(graph)
}

/// A branch head as the graph badges it; the lane is set when it is drawn.
pub fn tip_of(row: &BranchRow) -> BranchTipBadge {
    BranchTipBadge {
        name: row.info.name.clone(),
        revision: row.info.revision,
        serving: row.info.serving,
        protected: row.protected,
        lane: 0,
    }
}

/// The newest maximal common ancestor of two branch heads.
fn merge_base<P: InstallableProgram>(
    session: &Session<'_, P>,
    one: &str,
    other: &str,
) -> Result<Option<CommitId>, String> {
    let (one, other) = (find_branch(session, one)?, find_branch(session, other)?);
    let bases = session
        .branches()
        .merge_bases(&RefSpec::Head(one.branch()), &RefSpec::Head(other.branch()))
        .map_err(format_denial)?;
    Ok(bases.into_iter().max_by_key(CommitId::ordinal))
}

fn inventory<P: InstallableProgram>(
    home: &Home<P>,
    session: &Session<'_, P>,
) -> Result<InstalledProductBranches, String> {
    home.branches()
        .installed_product_branches(session)
        .map_err(|e| format!("Branch inventory: {e:?}"))
}

/// The branch's retained commits since it began, newest first, and whether
/// nothing older can be loaded.
fn trace<P: InstallableProgram>(
    home: &Home<P>,
    session: &Session<'_, P>,
    installed: &InstalledProductBranches,
    branch_name: &str,
    depth: usize,
) -> Result<(Vec<HistoryCommitRow>, bool), String> {
    let target_ordinal = find_branch(session, branch_name)?.branch().occurrence_ordinal();
    let meta = installed
        .branches()
        .iter()
        .find(|b| b.lifecycle_incarnation().ordinal() == target_ordinal)
        .ok_or_else(|| format!("Branch incarnation for '{branch_name}' not found."))?;
    let traversal = home
        .branches()
        .trace_product_branch_ancestry(session, meta.lifecycle_incarnation(), NonZeroUsize::new(depth))
        .map_err(|e| format!("History traversal: {e:?}"))?;
    let commits = traversal.commits().map(|step| {
        let parents: Vec<u64> = [step.parent().mainline(), step.parent().merged_source()]
            .into_iter()
            .flatten()
            .map(|p| p.ordinal())
            .collect();
        HistoryCommitRow {
            commit_id: *step.identity(),
            ordinal: step.identity().ordinal(),
            generation: step.generation(),
            parent_count: parents.len(),
            parents,
        }
    });
    // History a retirement removed or still fences is not loadable: the walk
    // is as complete as it can be.
    let loadable = !traversal.stops_at_retired_base() && !traversal.stops_at_retiring_history();
    Ok((commits.collect(), traversal.is_complete() || !loadable))
}
