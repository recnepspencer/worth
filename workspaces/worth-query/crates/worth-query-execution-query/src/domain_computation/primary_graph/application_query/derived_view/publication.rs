use worth_foundational::facade::{AspectKey, CanonicalFieldPath};
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::{EntityId, KindId};
use worth_runtime_bridge::facade::BridgeScopedRecipeInvalidation;
use worth_runtime_world::facade::{
    CompositeCommitIdentity, ProductBranchIdentity, ProductBranchIncarnation,
};

/// Canonical changes are translated to these dependency-level events before
/// publication. A field event also changes aspect readers; a whole-aspect
/// event changes every field reader of that aspect.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ViewChange {
    /// Record lifecycle can change, so every dependency on the entity is affected.
    Entity(EntityId),
    Aspect(EntityId, AspectKey),
    Field(EntityId, AspectKey, CanonicalFieldPath),
    Adjacency(EntityId, KindId, u8),
}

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
