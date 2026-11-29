#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum ApplicationRelationDeletionPolicy {
    RetainDanglingForAudit,
    CascadeDeleteRelations,
    RejectDeleteWithLiveRelations,
    RequireRelationDeletionInSameCommit,
    RequireRelationRetirement,
    /// Deleting the owner deletes every owned child in the same commit.
    /// Declared by `owned(key = .., cascade_delete = true)`, never alone.
    CascadeDeleteEntities,
}
