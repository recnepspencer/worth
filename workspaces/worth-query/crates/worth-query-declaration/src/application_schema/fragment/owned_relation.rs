//! A relation's declared source, and an owned relation's typed reader contract.
use super::{Entity, Fragment, Relation};
use crate::application_schema::ApplicationRelationRef;

/// A relation that names its source with `from = Entity`. The derive issues it,
/// so a read starting at the target names the entity it returns.
pub trait RelationFrom: Relation {
    type From: Entity;
}

/// A relation declared `owned(key = .., cascade_delete = ..)` with
/// `reference(Schema, Fragment)`. The derive issues it beside the law, so a
/// keyed child read names its relation and key and nothing else.
pub trait OwnedRelation<Schema>: RelationFrom {
    /// The fragment whose bindings encode the key.
    type Fragment: Fragment;

    fn owned_reference() -> ApplicationRelationRef<Schema, Self, Self::From, Self::To>
    where
        Self: Sized;
}
