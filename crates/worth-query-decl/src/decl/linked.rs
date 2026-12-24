//! A producer's cross-class inputs: a public projection of the one row its
//! subject reaches along declared single links.

use crate::{FieldId, FieldRef, FieldType, ProducerDecl, RelationDecl, WorthRelation};

/// One declared cross-class input: a public projection of the row the
/// subject reaches along single links.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LinkedInput {
    relation: RelationDecl,
    back: Option<RelationDecl>,
    field: FieldId,
}

impl LinkedInput {
    /// The subject's own link, out to its sole target.
    pub const fn relation(&self) -> &RelationDecl {
        &self.relation
    }

    /// The link arriving at that target from its sole source, on a path
    /// that turns back to read the source.
    pub const fn back(&self) -> Option<&RelationDecl> {
        self.back.as_ref()
    }

    pub const fn field(&self) -> FieldId {
        self.field
    }

    /// The entity whose field the path reads.
    pub const fn end(&self) -> &'static str {
        match &self.back {
            Some(back) => back.from(),
            None => self.relation.to(),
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
            back: None,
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
            back: Some(S::RELATION),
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
