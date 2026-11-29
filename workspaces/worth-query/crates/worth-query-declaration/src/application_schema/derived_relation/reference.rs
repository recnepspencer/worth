//! Typed names identify declared meaning, not physical relation records.
use crate::application_schema::{
    ApplicationEntityRef, ApplicationGraphMemberSelector as Member,
    ApplicationProjectedMemberDomainRef,
};
use std::marker::PhantomData;

/// A named derived relation with exact typed endpoint kinds.
pub struct ApplicationDerivedRelationRef<Schema, Relation, From, To> {
    name: &'static str,
    from: Member<'static>,
    to: Member<'static>,
    marker: PhantomData<fn() -> (Schema, Relation, From, To)>,
}

impl<S, R, F, T> Copy for ApplicationDerivedRelationRef<S, R, F, T> {}
impl<S, R, F, T> Clone for ApplicationDerivedRelationRef<S, R, F, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S, R, F, T> ApplicationDerivedRelationRef<S, R, F, T> {
    /// Records declared names; completed-schema validation checks their closure.
    pub const fn from_schema_identifiers(
        name: &'static str,
        from: &'static str,
        to: &'static str,
    ) -> Self {
        Self {
            name,
            from: Member::Entity(from),
            to: Member::Entity(to),
            marker: PhantomData,
        }
    }

    /// The declared derived relation name.
    pub const fn name(self) -> &'static str {
        self.name
    }

    /// The declared source entity kind.
    pub const fn from(self) -> &'static str {
        self.from.name()
    }

    /// The declared target entity kind.
    pub const fn to(self) -> &'static str {
        self.to.name()
    }

    /// Exact endpoint namespaces; names alone do not erase projected meaning.
    pub const fn from_member(self) -> Member<'static> {
        self.from
    }
    pub const fn to_member(self) -> Member<'static> {
        self.to
    }

    pub const fn to_projected<Carrier>(
        name: &'static str,
        from: ApplicationEntityRef<S, F>,
        to: ApplicationProjectedMemberDomainRef<S, T, Carrier>,
    ) -> Self {
        Self::with_endpoints(
            name,
            Member::Entity(from.name()),
            Member::Projected(to.name()),
        )
    }

    pub const fn from_projected<Carrier>(
        name: &'static str,
        from: ApplicationProjectedMemberDomainRef<S, F, Carrier>,
        to: ApplicationEntityRef<S, T>,
    ) -> Self {
        Self::with_endpoints(
            name,
            Member::Projected(from.name()),
            Member::Entity(to.name()),
        )
    }

    const fn with_endpoints(
        name: &'static str,
        from: Member<'static>,
        to: Member<'static>,
    ) -> Self {
        Self {
            name,
            from,
            to,
            marker: PhantomData,
        }
    }
}

impl<S, R, D> ApplicationDerivedRelationRef<S, R, D, D> {
    /// Names a homogeneous relation over an actual finite declared domain.
    pub const fn projected<C>(
        name: &'static str,
        domain: ApplicationProjectedMemberDomainRef<S, D, C>,
    ) -> Self {
        Self::with_endpoints(
            name,
            Member::Projected(domain.name()),
            Member::Projected(domain.name()),
        )
    }
}
