use crate::canonical_digest::canonical_digest;

use std::sync::Arc;

use crate::facade::BridgePreviewSessionHandle;
use crate::identity::{AsyncRequestTruthViewBasisIdentityTag, BridgeIdentity};
use crate::input::envelope::{TruthBranchIdentity, TruthCommitIdentity};
use crate::preview::BridgePreviewSessionLivenessObserver;
use crate::snapshot::TruthSnapshotIdentity;

pub type BridgeAsyncRequestTruthViewBasisIdentity =
    BridgeIdentity<AsyncRequestTruthViewBasisIdentityTag>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeAsyncRequestTruthViewBasisKind {
    Authoritative,
    BranchHead,
    Historical,
    Preview,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeAsyncRequestTruthViewBasis {
    basis_identity: BridgeAsyncRequestTruthViewBasisIdentity,
    kind: BridgeAsyncRequestTruthViewBasisKind,
    truth_branch_identity: Option<TruthBranchIdentity>,
    truth_commit_identity: Option<TruthCommitIdentity>,
    truth_snapshot_identity: Option<TruthSnapshotIdentity>,
    preview_session: Option<BridgePreviewSessionLivenessObserver>,
    canonical_basis: Arc<str>,
    digest: Arc<str>,
}

impl BridgeAsyncRequestTruthViewBasis {
    pub fn authoritative(
        branch_identity: TruthBranchIdentity,
        commit_identity: TruthCommitIdentity,
        snapshot_identity: TruthSnapshotIdentity,
    ) -> Self {
        Self::new(
            BridgeAsyncRequestTruthViewBasisKind::Authoritative,
            Some(branch_identity),
            Some(commit_identity),
            Some(snapshot_identity),
            None,
        )
    }

    pub fn branch_head(
        branch_identity: TruthBranchIdentity,
        snapshot_identity: TruthSnapshotIdentity,
    ) -> Self {
        Self::new(
            BridgeAsyncRequestTruthViewBasisKind::BranchHead,
            Some(branch_identity),
            None,
            Some(snapshot_identity),
            None,
        )
    }

    pub fn historical(
        branch_identity: TruthBranchIdentity,
        commit_identity: TruthCommitIdentity,
        snapshot_identity: TruthSnapshotIdentity,
    ) -> Self {
        Self::new(
            BridgeAsyncRequestTruthViewBasisKind::Historical,
            Some(branch_identity),
            Some(commit_identity),
            Some(snapshot_identity),
            None,
        )
    }

    pub fn preview(preview: &BridgePreviewSessionHandle) -> Self {
        Self::new(
            BridgeAsyncRequestTruthViewBasisKind::Preview,
            Some(preview.branches().relational().clone()),
            None,
            Some(*preview.snapshot_identity()),
            Some(preview.liveness_observer()),
        )
    }

    fn new(
        kind: BridgeAsyncRequestTruthViewBasisKind,
        truth_branch_identity: Option<TruthBranchIdentity>,
        truth_commit_identity: Option<TruthCommitIdentity>,
        truth_snapshot_identity: Option<TruthSnapshotIdentity>,
        preview_session: Option<BridgePreviewSessionLivenessObserver>,
    ) -> Self {
        let canonical_basis = Arc::<str>::from(format!(
            "bridge-async-request-truth-view-basis|kind={kind:?}|branch={}|commit={}|snapshot={}|preview-session={:?}",
            truth_branch_identity
                .as_ref()
                .map(TruthBranchIdentity::canonical_label)
                .unwrap_or_else(|| "-".to_owned()),
            truth_commit_identity
                .as_ref()
                .map(TruthCommitIdentity::canonical_label)
                .unwrap_or_else(|| "-".to_owned()),
            truth_snapshot_identity
                .as_ref()
                .map(TruthSnapshotIdentity::canonical_label)
                .unwrap_or_else(|| "-".to_owned()),
            preview_session.as_ref().map(BridgePreviewSessionLivenessObserver::incarnation),
        ));
        let digest = canonical_digest(&canonical_basis);
        Self {
            basis_identity: BridgeAsyncRequestTruthViewBasisIdentity::admit_bridge_owned(
                digest.for_domain("bridge-async-request-truth-view-basis-id"),
            ),
            kind,
            truth_branch_identity,
            truth_commit_identity,
            truth_snapshot_identity,
            preview_session,
            canonical_basis,
            digest: Arc::from(digest.for_domain("bridge-async-request-truth-view-basis")),
        }
    }

    pub fn basis_identity(&self) -> &BridgeAsyncRequestTruthViewBasisIdentity {
        &self.basis_identity
    }

    pub fn kind(&self) -> BridgeAsyncRequestTruthViewBasisKind {
        self.kind
    }

    pub fn truth_branch_identity(&self) -> Option<&TruthBranchIdentity> {
        self.truth_branch_identity.as_ref()
    }

    pub fn truth_commit_identity(&self) -> Option<&TruthCommitIdentity> {
        self.truth_commit_identity.as_ref()
    }

    pub fn truth_snapshot_identity(&self) -> Option<&TruthSnapshotIdentity> {
        self.truth_snapshot_identity.as_ref()
    }

    pub(crate) fn preview_session(
        &self,
    ) -> Option<&crate::facade::BridgePreviewSessionLivenessObserver> {
        self.preview_session.as_ref()
    }

    pub fn canonical_basis(&self) -> &str {
        self.canonical_basis.as_ref()
    }

    pub fn digest(&self) -> &str {
        self.digest.as_ref()
    }
}
#[cfg(test)]
#[path = "truth_basis_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
