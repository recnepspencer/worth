use worth_relational::facade::history::BranchId;
use worth_runtime_bridge::facade::BridgeScopedRecipeInvalidation;
use worth_runtime_world::facade::{
    CompositeCommitIdentity, ProductBranchIdentity, ProductBranchIncarnation,
};

pub use worth_runtime_bridge::facade::BridgeRelationalRecipeScope as ViewChange;

pub struct ViewPublicationBasis<'a> {
    pub before: &'a CompositeCommitIdentity,
    pub relational_branch: &'a BranchId,
    pub product_branch: &'a ProductBranchIdentity,
    pub incarnation: ProductBranchIncarnation,
}

pub struct PreparedViewTransition {
    pub before: CompositeCommitIdentity,
    pub revision: u64,
    pub targets: BridgeScopedRecipeInvalidation,
    pub work_units: usize,
}

#[cfg(test)]
mod tests;
