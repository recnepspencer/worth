//! An owned relation's typed reader contract.
use super::{Entity, Fragment, Relation};
use crate::application_schema::ApplicationRelationRef;

/// A relation declared `owned(key = .., cascade_delete = ..)` with
/// `reference(Schema, Fragment)`. The derive issues it beside the law, so a
/// keyed child read names its relation and key and nothing else.
pub trait OwnedRelation<Schema>: Relation {
    /// The relation's source: the keyed child.
    type Child: Entity;
    /// The fragment whose bindings encode the key.
    type Fragment: Fragment;

    fn owned_reference() -> ApplicationRelationRef<Schema, Self, Self::Child, Self::To>
    where
        Self: Sized;
}
