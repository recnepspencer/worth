//! A schema-affine roster of stored relations for authoring invariant scope.
use std::marker::PhantomData;

use super::{ApplicationInvariantScopeTarget, ApplicationRelationRef, ApplicationSchema};

pub trait ApplicationRelationFamily<Schema: ApplicationSchema> {
    fn relations() -> impl Iterator<Item = ApplicationRelationFamilyMember<Schema>>;
}

/// A heterogeneous family can erase individual relation types while retaining
/// the schema and the declared endpoint names.
pub struct ApplicationRelationFamilyMember<Schema> {
    name: &'static str,
    from: &'static str,
    to: &'static str,
    schema: PhantomData<fn() -> Schema>,
}

impl<Schema, Relation, Source, To> From<ApplicationRelationRef<Schema, Relation, Source, To>>
    for ApplicationRelationFamilyMember<Schema>
{
    fn from(relation: ApplicationRelationRef<Schema, Relation, Source, To>) -> Self {
        Self {
            name: relation.name(),
            from: relation.from(),
            to: relation.to(),
            schema: PhantomData,
        }
    }
}

impl<Schema> ApplicationRelationFamilyMember<Schema> {
    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn endpoints(&self) -> (&'static str, &'static str) {
        (self.from, self.to)
    }

    pub fn into_invariant_target(self) -> ApplicationInvariantScopeTarget {
        ApplicationInvariantScopeTarget::Relation(self.name.to_owned())
    }
}
