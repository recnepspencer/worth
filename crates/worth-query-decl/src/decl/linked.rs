//! A producer's cross-class inputs: a public projection of the one row its
//! subject reaches along declared single links.

use crate::{
    ClassChild, EntityDecl, FieldId, FieldRef, FieldType, ProducerDecl, RelationDecl, WorthRelation,
};

/// One declared cross-class input: a public projection of the row the
/// subject reaches along single links.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LinkedInput {
    relation: RelationDecl,
    target: Target,
    field: FieldId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Target {
    Direct,
    Back(RelationDecl),
    KeyedChild(EntityDecl),
}

impl LinkedInput {
    /// The subject's own link, out to its sole target.
    pub const fn relation(&self) -> &RelationDecl {
        &self.relation
    }

    /// The link arriving at that target from its sole source, on a path
    /// that turns back to read the source.
    pub const fn back(&self) -> Option<&RelationDecl> {
        match &self.target {
            Target::Back(back) => Some(back),
            Target::Direct | Target::KeyedChild(_) => None,
        }
    }

    /// The authored child selected by its owner-relative key, if any.
    pub const fn keyed_child(&self) -> Option<&EntityDecl> {
        match &self.target {
            Target::KeyedChild(child) => Some(child),
            Target::Direct | Target::Back(_) => None,
        }
    }

    pub const fn field(&self) -> FieldId {
        self.field
    }

    /// The entity whose field the path reads.
    pub const fn end(&self) -> &'static str {
        match &self.target {
            Target::Back(back) => back.from(),
            Target::Direct => self.relation.to(),
            Target::KeyedChild(child) => child.name(),
        }
    }
}

impl ProducerDecl {
    /// Typed cross-class input, separate from ordinary row access: a
    /// `public_projection` field of the subject's sole `R` target.
    pub const fn linked_field<R: WorthRelation, T: FieldType, const I: u16>(
        field: FieldRef<R::To, T, I>,
    ) -> LinkedInput {
        LinkedInput {
            relation: R::RELATION,
            target: Target::Direct,
            field: field.id(),
        }
    }

    /// The same input one link further: out to the subject's sole `R`
    /// target, then back to the sole row whose `S` edge names that target.
    pub const fn linked_through<R, S, T, const I: u16>(
        field: FieldRef<S::From, T, I>,
    ) -> LinkedInput
    where
        R: WorthRelation,
        S: WorthRelation<To = R::To>,
        T: FieldType,
    {
        LinkedInput {
            relation: R::RELATION,
            target: Target::Back(S::RELATION),
            field: field.id(),
        }
    }

    /// A public projection of a keyed child of the subject's sole `R` target.
    pub const fn linked_keyed<
        R: WorthRelation,
        E: ClassChild<Owner = R::To>,
        T: FieldType,
        const I: u16,
    >(
        field: FieldRef<E, T, I>,
    ) -> LinkedInput {
        LinkedInput {
            relation: R::RELATION,
            target: Target::KeyedChild(E::ENTITY),
            field: field.id(),
        }
    }

    pub const fn linked(mut self, linked: &'static [LinkedInput]) -> Self {
        self.linked = linked;
        self
    }

    pub const fn linked_inputs(&self) -> &'static [LinkedInput] {
        self.linked
    }
}
