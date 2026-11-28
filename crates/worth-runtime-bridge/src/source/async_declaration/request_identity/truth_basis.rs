use crate::canonical_digest::canonical_digest;

use std::sync::Arc;
use worth_relational::facade::identity::EntityId;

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
    dependencies: Option<Arc<[EntityId]>>,
    native_basis: Option<crate::relational_source::AdmittedRelationalAsyncBasis>,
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
            None,
        )
    }

    fn new(
        kind: BridgeAsyncRequestTruthViewBasisKind,
        truth_branch_identity: Option<TruthBranchIdentity>,
        truth_commit_identity: Option<TruthCommitIdentity>,
        truth_snapshot_identity: Option<TruthSnapshotIdentity>,
        preview_session: Option<BridgePreviewSessionLivenessObserver>,
        dependencies: Option<Arc<[EntityId]>>,
    ) -> Self {
        let mut canonical_basis = format!(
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
        );
        if let Some(dependencies) = &dependencies {
            use std::fmt::Write as _;
            canonical_basis.push_str("|dependency-entities=");
            for entity in dependencies.iter() {
                write!(
                    canonical_basis,
                    "{}:{}:{},",
                    entity.partition_id.0, entity.local_slot.0, entity.generation.0,
                )
                .expect("writing to a string is infallible");
            }
        }
        let digest = canonical_digest(&canonical_basis);
        Self {
            basis_identity: BridgeAsyncRequestTruthViewBasisIdentity::admit_bridge_owned(
                digest.for_domain("bridge-async-request-truth-view-basis-id"),
            ),
            kind,
            dependencies,
            native_basis: None,
            truth_branch_identity,
            truth_commit_identity,
            truth_snapshot_identity,
            preview_session,
            canonical_basis: canonical_basis.into(),
            digest: Arc::from(digest.for_domain("bridge-async-request-truth-view-basis")),
        }
    }

    /// Narrow currency to the entities observed by the installed request.
    /// Omitting a scope watches the whole branch.
    pub fn with_dependency_entities(self, entities: impl IntoIterator<Item = EntityId>) -> Self {
        let mut entities: Vec<_> = entities.into_iter().collect();
        entities.sort_unstable();
        entities.dedup();
        if entities.is_empty() {
            return self;
        }
        Self::new(
            self.kind,
            self.truth_branch_identity,
            self.truth_commit_identity,
            self.truth_snapshot_identity,
            self.preview_session,
            Some(entities.into()),
        )
    }

    pub(crate) fn dependency_entities(&self) -> Option<&[EntityId]> {
        self.dependencies.as_deref()
    }

    pub(crate) fn native_basis(
        &self,
    ) -> Option<crate::relational_source::AdmittedRelationalAsyncBasis> {
        self.native_basis
    }

    pub(crate) fn retain_native_basis(
        &mut self,
        basis: crate::relational_source::AdmittedRelationalAsyncBasis,
    ) {
        self.native_basis = Some(basis);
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
