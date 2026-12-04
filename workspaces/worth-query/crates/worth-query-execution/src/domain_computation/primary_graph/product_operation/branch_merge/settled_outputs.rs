//! What a settlement set aside, read again from history after the fact.
//!
//! A merge, approval, promotion, pick or revert carries none of what producers
//! derived, and its target derives those outputs again once it settles. A
//! settlement interrupted before that, or asked for once more, needs the same
//! outputs. Its commit names the head it settled onto, the source it merged and
//! the patch it used, so drafting it again from those gives them, and nothing
//! has to be recorded beside it.
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_world::facade::{CommitParentEdge, PatchDirection, ProductBranchObservation};

use super::commit_patch::{
    edge, WorthQueryPatchParent, WorthQueryPatchUse, WorthQueryPatchedCommit,
};
use super::derived_touches::WorthQueryDerivedOutput;
use super::disclosure::Projection;
use super::patch_edge::PatchEdge;
use super::WorthQueryBranchMergeDenial as Denial;
use super::{
    decide, Decided, DraftPurpose, Drafting, WorthQueryMergePolicies, WorthQueryMergeResolutions,
};
use crate::basis::WorthQueryProductBranch;
use crate::domain_computation::primary_graph::home_branch_catalog::{
    observe_ancestor, walk_branch_history,
};
use {
    crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

/// The outputs the latest settlement of `branch` set aside, as drafting it again
/// from the head it settled onto gives them. None where the branch never settled
/// one. A pick of a commit outside the branch's history cannot be read again
/// from it, and is `HistoryUnavailable`, as is history retirement removed. A
/// patch of a merge commit is drafted against the parent its settlement named.
///
/// Complexity: O(the branch's commits since its latest settlement + that
/// settlement's draft).
pub fn settled_outputs<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    policies: &WorthQueryMergePolicies<Schema>,
    branch: WorthQueryProductBranch,
) -> Result<Vec<WorthQueryDerivedOutput>, Denial> {
    let execution =
        &phase.checked_execution_request_for(application.inner.runtime.product_runtime_ref())?;
    let (mut settled, mut before) = (None::<ProductBranchObservation>, None);
    walk_branch_history(application, execution, branch, |observed| {
        if settled.is_some() {
            before = Some(observed.clone());
            return Ok(false);
        }
        let settles = observed.merged_source().is_some() || observed.patched().is_some();
        settled = settles.then(|| observed.clone());
        Ok(true)
    })
    .map_err(|_| Denial::HistoryUnavailable)?;
    let (Some(settled), Some(before)) = (settled, before) else {
        return Ok(Vec::new());
    };
    let ancestor = |commit| {
        observe_ancestor(application, execution, &settled, commit)
            .map_err(|_| Denial::HistoryUnavailable)
    };
    let (shown, resolutions) = (Projection::Whole, WorthQueryMergeResolutions::NONE);
    let drafting = |source, patch| Drafting {
        target: &before,
        source,
        patch,
        shown: &shown,
        resolutions: &resolutions,
        purpose: DraftPurpose::Owed,
    };
    let decided = match (settled.merged_source(), settled.patched()) {
        (Some(source), _) => {
            let source = ancestor(source)?;
            decide(application, phase, policies, drafting(&source, None))?
        }
        (None, Some((commit, direction))) => {
            let commit = ancestor(&commit)?;
            let usage = match direction {
                PatchDirection::Compensate => WorthQueryPatchUse::Revert,
                PatchDirection::Forward => WorthQueryPatchUse::Pick { redundant: false },
                PatchDirection::Reapply => WorthQueryPatchUse::Pick { redundant: true },
            };
            // The parent the patch was taken against, as the settlement named
            // it: a merge's change against either parent differs.
            let parent = match settled.patched_edge() {
                Some(CommitParentEdge::MergedSource) => WorthQueryPatchParent::Mainline(1),
                Some(CommitParentEdge::Mainline) | None => WorthQueryPatchParent::Mainline(0),
            };
            let patched = WorthQueryPatchedCommit {
                commit: &commit,
                parent,
            };
            let Some((patch, standing)) = edge(application, phase, &before, patched, usage)? else {
                return Ok(Vec::new());
            };
            let edge = PatchEdge {
                patch: &patch,
                direction,
                held: standing.held(),
            };
            decide(application, phase, policies, drafting(&commit, Some(edge)))?
        }
        (None, None) => return Ok(Vec::new()),
    };
    Ok(match decided {
        Decided::AlreadyCurrent => Vec::new(),
        Decided::Conflicted(preview) | Decided::Shown(preview) | Decided::Clean(preview, _) => {
            preview.derived_outputs().to_vec()
        }
    })
}
