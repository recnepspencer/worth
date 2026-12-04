//! An exact recovered checkpoint component supplies every managed index stamp.
use sha2::{Digest, Sha256};
use worth_foundational::FoundationalBranchTarget;
use worth_relational_branch::internal_port::{
    branch::basis_descriptor::RelationalBranchBasisDescriptor,
    validation::candidate_source::image::checkpoint::ManagedIndexCheckpointPosition,
};
use worth_relational_contracts::internal_port::{
    history::data::coordinates::CommitId, schema::data::SchemaVersionId,
};

pub(crate) fn position(
    basis: &RelationalBranchBasisDescriptor,
    schema: SchemaVersionId,
) -> Result<Option<ManagedIndexCheckpointPosition>, rmp_serde::encode::Error> {
    let FoundationalBranchTarget::Basis(target) = basis.reference().target() else {
        return Ok(None);
    };
    // The branch registry keeps retired identifiers unavailable for reuse.
    let branch = basis.branch_id();
    let branch_name = Sha256::digest(branch.0.as_bytes());
    let branch_lineage = Sha256::digest(rmp_serde::to_vec_named(basis)?).into();
    Ok(Some(ManagedIndexCheckpointPosition {
        branch: branch.clone(),
        commit: CommitId(target.selected_commit_id()),
        version: target.version_id(),
        schema,
        branch_incarnation: u64::from_be_bytes(branch_name[..8].try_into().expect("SHA-256 width")),
        branch_lineage,
    }))
}
