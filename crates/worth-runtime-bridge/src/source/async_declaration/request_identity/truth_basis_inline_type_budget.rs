//! Unit-only layout evidence; constructs no runtime, proof or authority.
use super::*;

pub(crate) fn collect(census: &mut crate::inline_type_sizes::Census) {
    {
        let mut owner = census.owner::<BridgeAsyncRequestTruthViewBasis>("crates/worth-runtime-bridge/src/source/async_declaration/request_identity/truth_basis.rs", "BridgeAsyncRequestTruthViewBasis", 128 * 1024);
        owner.field::<BridgeAsyncRequestTruthViewBasisIdentity>("basis_identity");
        owner.field::<BridgeAsyncRequestTruthViewBasisKind>("kind");
        owner.field::<Option<Arc<[worth_relational::facade::identity::EntityId]>>>("dependencies");
        owner.field::<Option<crate::relational_source::AdmittedRelationalAsyncBasis>>(
            "native_basis",
        );
        owner.field::<Option<TruthBranchIdentity>>("truth_branch_identity");
        owner.field::<Option<TruthCommitIdentity>>("truth_commit_identity");
        owner.field::<Option<TruthSnapshotIdentity>>("truth_snapshot_identity");
        owner.field::<Option<crate::facade::BridgePreviewSessionLivenessObserver>>(
            "preview_session",
        );
        owner.field::<Arc<str>>("canonical_basis");
        owner.field::<Arc<str>>("digest");
    }
}
