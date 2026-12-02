use serde::{Deserialize, Serialize};
use worth_foundational::FoundationalBranchReferenceGeneration;

use crate::branch::target::RelationalBranchTarget;
use crate::branch::version::RelationalBranchVersion;
use crate::history::data::{BranchId, CommitId};

/// One canonical branch lifecycle transition.
/// Ordinary transitions may be durable; retained forks require live custody
/// and explicitly refuse historical tail reconstruction.
///
/// It is runtime-neutral (D11): branches are named, never identified by a
/// process-local runtime, and a fork's source head is a branch target in the
/// canonical runtime frame. Two runtimes performing the same transition on
/// the same canonical history record the same value.
///
/// Every variant names the exact prior state it was performed against, so
/// recovery can refuse a transition that does not apply to the branch it
/// replays onto.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum RelationalBranchTransition {
    /// `target` came into existence as a fork of `source` at `source_head`.
    Fork {
        target: BranchId,
        source: BranchId,
        source_generation: FoundationalBranchReferenceGeneration,
        source_truth_version: RelationalBranchVersion,
        source_head: RelationalBranchTarget,
    },
    /// A process-local fork selected an actually retained immutable source,
    /// without asserting that the source reference was still current.
    RetainedFork {
        target: BranchId,
        source: BranchId,
        source_generation: FoundationalBranchReferenceGeneration,
        source_truth_version: RelationalBranchVersion,
        source_head: RelationalBranchTarget,
    },
    /// `branch` stopped accepting commits; its generation advanced.
    Archive {
        branch: BranchId,
        prior_generation: FoundationalBranchReferenceGeneration,
        prior_truth_version: RelationalBranchVersion,
    },
    /// `branch` was marked for deletion while operations still held it; its
    /// name is retired.
    DeletionRequested {
        branch: BranchId,
        prior_generation: FoundationalBranchReferenceGeneration,
        prior_truth_version: RelationalBranchVersion,
    },
    /// `branch` was removed and its head, `head_commit`, retired; its name is
    /// retired.
    Delete {
        branch: BranchId,
        prior_generation: FoundationalBranchReferenceGeneration,
        prior_truth_version: RelationalBranchVersion,
        head_commit: Option<CommitId>,
    },
    /// `branch`'s head moved to `head`, a commit already retained in its
    /// history, without authoring a commit. Its reference generation and
    /// truth version each advanced by exactly one.
    Navigate {
        branch: BranchId,
        prior_generation: FoundationalBranchReferenceGeneration,
        prior_truth_version: RelationalBranchVersion,
        head: RelationalBranchTarget,
    },
}

impl RelationalBranchTransition {
    /// The branch this transition changes: a fork's target, otherwise the
    /// archived, deleted or navigated branch.
    pub fn branch(&self) -> &BranchId {
        match self {
            Self::Fork { target, .. } | Self::RetainedFork { target, .. } => target,
            Self::Archive { branch, .. }
            | Self::DeletionRequested { branch, .. }
            | Self::Delete { branch, .. }
            | Self::Navigate { branch, .. } => branch,
        }
    }
}
