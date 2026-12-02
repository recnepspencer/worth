//! What a caller reviewed of a merge, as it can be sent away and back.
use std::{fmt, str::FromStr};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_query::HistoryRefValue;
use worth_query_execution_runtime::facade::ports::ProductBranchInternalPort as _;
use worth_runtime_world::facade::ProductBranchObservation;

use super::WorthQueryBranchMergeDenial as Denial;
use crate::basis::WorthQueryProductBranch;
use crate::domain_computation::primary_graph::home_branch_catalog::disclose_head;
use crate::domain_computation::primary_graph::workflow::merge::WorkflowMergeSide;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

const PREFIX: &str = "wm1";
const SEPARATOR: char = '.';

/// One head: which branch it is of, and its commit. A branch deleted and cut again
/// under its name is another branch.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct ReviewedHead {
    branch: u64,
    commit: HistoryRefValue,
}

/// The two heads a preview was of, and which of them is merged into which. It is
/// text that a client can keep, and it grants nothing.
#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub struct WorthQueryMergeReview {
    target: ReviewedHead,
    source: ReviewedHead,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidMergeReview;

/// How a merge is not the one reviewed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryMergeReviewMismatch {
    /// The two branches are exchanged.
    Exchanged,
    /// The branch of this side is another than the one reviewed.
    OtherBranch(WorkflowMergeSide),
    /// The branch of this side is past the reviewed head.
    Moved(WorkflowMergeSide),
}

impl WorthQueryMergeReview {
    #[cfg(test)]
    pub(super) const fn from_canonical_heads(
        target_branch: u64,
        target_commit: HistoryRefValue,
        source_branch: u64,
        source_commit: HistoryRefValue,
    ) -> Self {
        Self {
            target: ReviewedHead {
                branch: target_branch,
                commit: target_commit,
            },
            source: ReviewedHead {
                branch: source_branch,
                commit: source_commit,
            },
        }
    }

    pub(super) const fn canonical_heads(&self) -> [(u64, &[u8; 32]); 2] {
        [
            (self.target.branch, self.target.commit.opaque_bytes()),
            (self.source.branch, self.source.commit.opaque_bytes()),
        ]
    }

    pub(super) fn of<S>(
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        execution: &ExecutionRequest<'_, '_>,
        (target, source): (&ProductBranchObservation, &ProductBranchObservation),
    ) -> Result<Self, Denial> {
        let head = |observed: &ProductBranchObservation| {
            Ok::<_, Denial>(ReviewedHead {
                branch: observed.lifecycle_incarnation().ordinal(),
                commit: disclose_head(application, execution, observed)?,
            })
        };
        Ok(Self {
            target: head(target)?,
            source: head(source)?,
        })
    }

    /// Whether a merge of these branches is the one reviewed. No head is read.
    pub fn check_branches(
        &self,
        into: WorthQueryProductBranch,
        from: WorthQueryProductBranch,
    ) -> Result<(), WorthQueryMergeReviewMismatch> {
        use WorthQueryMergeReviewMismatch as Mismatch;
        let named = [into, from].map(|branch| branch.occurrence().ordinal());
        match [
            named[0] == self.target.branch,
            named[1] == self.source.branch,
        ] {
            [true, true] => Ok(()),
            _ if named == [self.source.branch, self.target.branch] => Err(Mismatch::Exchanged),
            [false, _] => Err(Mismatch::OtherBranch(WorkflowMergeSide::Target)),
            [true, false] => Err(Mismatch::OtherBranch(WorkflowMergeSide::Source)),
        }
    }

    /// Whether these heads of its branches are the ones reviewed.
    pub fn check_heads<S>(
        &self,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        execution: &ExecutionRequest<'_, '_>,
        heads: (&ProductBranchObservation, &ProductBranchObservation),
    ) -> Result<Option<WorthQueryMergeReviewMismatch>, Denial> {
        use WorthQueryMergeReviewMismatch as Mismatch;
        let now = Self::of(application, execution, heads)?;
        Ok(if now.target != self.target {
            Some(Mismatch::Moved(WorkflowMergeSide::Target))
        } else if now.source != self.source {
            Some(Mismatch::Moved(WorkflowMergeSide::Source))
        } else {
            None
        })
    }
}

impl fmt::Display for WorthQueryMergeReview {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(PREFIX)?;
        for head in [self.target, self.source] {
            let ReviewedHead { branch, commit } = head;
            write!(formatter, "{SEPARATOR}{branch:x}{SEPARATOR}{commit}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for WorthQueryMergeReview {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

impl FromStr for WorthQueryMergeReview {
    type Err = InvalidMergeReview;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let parts: Vec<&str> = text.split(SEPARATOR).collect();
        let [PREFIX, target, target_commit, source, source_commit] = parts[..] else {
            return Err(InvalidMergeReview);
        };
        let head = |branch: &str, commit: &str| {
            let spelled = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
            let canonical = branch == "0" || !branch.starts_with('0');
            if !canonical || !branch.bytes().all(spelled) {
                return Err(InvalidMergeReview);
            }
            Ok(ReviewedHead {
                branch: u64::from_str_radix(branch, 16).map_err(|_| InvalidMergeReview)?,
                commit: commit.parse().map_err(|_| InvalidMergeReview)?,
            })
        };
        Ok(Self {
            target: head(target, target_commit)?,
            source: head(source, source_commit)?,
        })
    }
}

impl std::error::Error for InvalidMergeReview {}

impl fmt::Display for InvalidMergeReview {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("invalid merge review")
    }
}

impl Serialize for WorthQueryMergeReview {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for WorthQueryMergeReview {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = <String as Deserialize>::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}
