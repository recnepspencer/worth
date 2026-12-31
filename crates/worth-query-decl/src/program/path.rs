//! The declaration of a producer that follows containment from a root.

use crate::decl::WorthEntity;
use crate::decl::WorthIndex;
use crate::decl::WorthRelation;
use crate::program::WorthSettledRow;
use crate::row::FieldRef;
use crate::{
    decl::IndexDecl, decl::LinkedInput, decl::RelationDecl, program::SettledDecl, row::FieldId,
    EntityRef,
};

/// The root field starts the walk. The index finds members and the relation
/// names the next container, if there is one.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PathDecl {
    name: &'static str,
    pub version: u16,
    pub root: FieldId,
    pub steps: IndexDecl,
    pub inward: RelationDecl,
    pub row: SettledDecl,
    pub max_depth: u16,
    pub reads: &'static [FieldId],
    pub probes: &'static [IndexDecl],
    pub labels: &'static [FieldId],
    pub linked: &'static [LinkedInput],
}
impl PathDecl {
    pub const fn new<W, R, const I: u16>(
        root: FieldRef<W::Root, EntityRef<W::Container>, I>,
        max_depth: u16,
    ) -> Self
    where
        W: WorthPathProducer,
        R: WorthRelation<From = W::Step, To = W::Container>,
    {
        Self {
            name: W::NAME,
            version: 1,
            root: root.id(),
            steps: W::Steps::INDEX,
            inward: R::RELATION,
            row: W::Row::SETTLED,
            max_depth,
            reads: &[],
            probes: &[],
            labels: &[],
            linked: &[],
        }
    }
    pub const fn name(&self) -> &'static str {
        self.name
    }
    pub const fn with_version(self, version: u16) -> Self {
        Self { version, ..self }
    }
    pub const fn reads(self, reads: &'static [FieldId]) -> Self {
        Self { reads, ..self }
    }
    pub const fn probes(self, probes: &'static [IndexDecl]) -> Self {
        Self { probes, ..self }
    }
    pub const fn labels(self, labels: &'static [FieldId]) -> Self {
        Self { labels, ..self }
    }
    pub const fn linked(self, linked: &'static [LinkedInput]) -> Self {
        Self { linked, ..self }
    }
}

// v2-guard: law-trait
pub trait WorthPathProducer:
    super::settled::WitnessedProducer + crate::program::WorthReadSet + Sized
{
    const PATHS: PathDecl;
    type Root: WorthEntity;
    type Container: WorthEntity;
    type Step: WorthEntity;
    type Steps: WorthIndex<On = Self::Step>;
    type Row: WorthSettledRow;
}
