//! Rows identified by the path that reached them and its authored witnesses.

use crate::{
    EntityDecl, EntityId, EntityRef, FieldId, FieldRef, IndexDecl, LinkedInput, RelationDecl,
    Settled, WorthBinaryValue, WorthEntity, WorthIndex, WorthRelation, WorthRow,
};
use std::marker::PhantomData;

/// A path key consists of its root and every step in traversal order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SettledDecl {
    layout: EntityDecl,
    partition: u16,
}

impl SettledDecl {
    pub const fn path(layout: EntityDecl, partition: u16) -> Self {
        Self { layout, partition }
    }

    pub const fn name(&self) -> &'static str {
        self.layout.name()
    }
    pub const fn layout(&self) -> &EntityDecl {
        &self.layout
    }
    pub const fn partition(&self) -> u16 {
        self.partition
    }
}

/// Restricted fields, if any, are computed independently of existence.
// v2-guard: law-trait
pub trait DetailPayload: 'static {}
pub enum NoDetail {}
impl DetailPayload for NoDetail {}

/// Only settlement may write rows of this kind.
// v2-guard: law-trait
pub trait WorthSettledRow: WorthRow<Kind = Settled> {
    const SETTLED: SettledDecl;
    type Key: Clone + Ord + 'static;
    type Open: WorthBinaryValue + Eq + 'static;
    type Detail: DetailPayload;
    fn open_slots(open: Self::Open) -> Result<Vec<Option<crate::Value>>, crate::Error>;
}

/// A disclosed settlement identity. A witness change replaces it.
pub struct SettledRef<R: WorthSettledRow>(EntityId, PhantomData<fn() -> R>);

impl<R: WorthSettledRow> SettledRef<R> {
    pub fn disclosed(row: &worth_authz::DisclosedRow) -> Result<Self, crate::Error> {
        let id = row.row().entity();
        let expected = R::SETTLED.layout.table();
        if id.table() != expected {
            return Err(crate::Error::WrongTable {
                entity: R::ROW_NAME,
                expected,
                found: id.table(),
            });
        }
        Ok(Self(id, PhantomData))
    }
    pub const fn id(self) -> EntityId {
        self.0
    }
}
impl<R: WorthSettledRow> Copy for SettledRef<R> {}
impl<R: WorthSettledRow> Clone for SettledRef<R> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<R: WorthSettledRow> PartialEq for SettledRef<R> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl<R: WorthSettledRow> Eq for SettledRef<R> {}
impl<R: WorthSettledRow> Ord for SettledRef<R> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.cmp(&other.0)
    }
}
impl<R: WorthSettledRow> PartialOrd for SettledRef<R> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

mod sealed {
    use super::*;
    // v2-guard: law-trait
    pub trait Reference<R> {
        type Handle: Copy + Ord + 'static;
    }
    impl<E: WorthEntity> Reference<E> for () {
        type Handle = EntityRef<E>;
    }
    impl<R: WorthSettledRow> Reference<R> for Settled {
        type Handle = SettledRef<R>;
    }
    // v2-guard: law-trait
    pub trait End {}
    impl<R: WorthRow> End for R where R::Kind: Reference<R> {}
}

/// The row kind fixes the only handle an end may use.
// v2-guard: law-trait
pub trait JoinEnd: WorthRow + sealed::End {
    type Ref: Copy + Ord + 'static;
}
impl<R: WorthRow> JoinEnd for R
where
    R::Kind: sealed::Reference<R>,
{
    type Ref = <R::Kind as sealed::Reference<R>>::Handle;
}

pub type EndRef<E> = <E as JoinEnd>::Ref;
pub type OpenOf<R> = <R as WorthSettledRow>::Open;
pub type DetailOf<R> = <R as WorthSettledRow>::Detail;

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
    pub const fn linked(self, linked: &'static [LinkedInput]) -> Self {
        Self { linked, ..self }
    }
}

// v2-guard: law-trait
pub trait WorthPathProducer: Sized + 'static {
    const NAME: &'static str;
    const PATHS: PathDecl;
    type Root: WorthEntity;
    type Container: WorthEntity;
    type Step: WorthEntity;
    type Steps: WorthIndex<On = Self::Step>;
    type Row: WorthSettledRow;
}
