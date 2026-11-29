//! The exact owned-relation law a commit broke, borrowed from Relational.
use worth_foundational::facade::AspectValue;
use worth_relational::facade::{
    identity::{EntityId, RelationId},
    transactions::{ConflictClass, TransactionCommitError},
};

/// A commit refused by an `owned(key = .., cascade_delete = ..)` relation.
/// Nothing of the refused commit was applied.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryOwnedRelationRefusal {
    /// Two live children of `owner` would hold `key`.
    OwnedKeyCollision { owner: EntityId, key: AspectValue },
    /// `blocking_relation`, from outside the deleted closure, forbids deleting
    /// `child`.
    DeletionRestricted {
        child: EntityId,
        blocking_relation: RelationId,
    },
}

impl WorthQueryOwnedRelationRefusal {
    pub fn from_commit(error: &TransactionCommitError) -> Option<Self> {
        let TransactionCommitError::Conflict { error, .. } = error else {
            return None;
        };
        match &error.class {
            ConflictClass::OwnedKeyCollision { owner, key, .. } => Some(Self::OwnedKeyCollision {
                owner: *owner,
                key: key.clone(),
            }),
            ConflictClass::DeletionRestricted {
                child,
                blocking_relation,
                ..
            } => Some(Self::DeletionRestricted {
                child: *child,
                blocking_relation: *blocking_relation,
            }),
            _ => None,
        }
    }
}

worth_query_admission::query_denial_report!(WorthQueryOwnedRelationRefusal, denial => {
    use worth_query_admission::query_denial_description as describe;
    match denial {
        Self::OwnedKeyCollision { .. } =>
            describe!("query.contracts.owned_key_collision", Conflict, "The owner already has a child with this key."),
        Self::DeletionRestricted { .. } =>
            describe!("query.contracts.deletion_restricted", RelationLaw, "Something outside the deletion still uses an owned child."),
    }
});

impl std::error::Error for WorthQueryOwnedRelationRefusal {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
