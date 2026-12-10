//! Relations an invariant reads along: one typed hop from each row of its
//! scope to the neighbours a declared relation joins it to.

use std::fmt;
use std::marker::PhantomData;

use worth_id::TableId;

use super::rows::{Row, ScopeRows};
use crate::{Error, WorthEntity, WorthRelation};

/// Which way an invariant follows a relation from its own rows.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum FollowDirection {
    /// To the targets of the row's own edges: `From -> To`.
    Targets,
    /// To the sources of the edges arriving at the row: `To <- From`.
    Sources,
}

/// A followed relation as a program lists it, without its types: the
/// relation's persisted name, the direction, and the neighbours' entity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FollowDecl {
    relation: &'static str,
    direction: FollowDirection,
    neighbor: &'static str,
    neighbor_table: TableId,
    neighbor_fields: usize,
}

impl FollowDecl {
    pub const fn relation(&self) -> &'static str {
        self.relation
    }

    pub const fn direction(&self) -> FollowDirection {
        self.direction
    }

    /// The entity whose rows the hop reaches.
    pub const fn neighbor(&self) -> &'static str {
        self.neighbor
    }

    /// The table of the rows the hop reaches.
    pub const fn neighbor_table(&self) -> TableId {
        self.neighbor_table
    }

    pub(super) const fn neighbor_fields(&self) -> usize {
        self.neighbor_fields
    }
}

/// A relation an invariant over rows of `E` reads along, listed in
/// [`WorthInvariant::FOLLOWS`](crate::WorthInvariant::FOLLOWS).
///
/// [`Follow::targets`] admits only a relation whose `From` is `E`, and
/// [`Follow::sources`] only one whose `To` is `E`, so a rule cannot follow
/// a relation from a table it does not join. A self-relation such as
/// `BlockedBy: Task -> Task` may be followed both ways.
pub struct Follow<E> {
    decl: FollowDecl,
    subject: PhantomData<fn() -> E>,
}

impl<E: WorthEntity> Follow<E> {
    /// Follow `R` out of each row to the targets of its edges.
    pub const fn targets<R: WorthRelation<From = E>>() -> Self {
        Self::reaching::<R::To>(R::RELATION.name(), FollowDirection::Targets)
    }

    /// Follow `R` back from each row to the sources of its incoming edges.
    pub const fn sources<R: WorthRelation<To = E>>() -> Self {
        Self::reaching::<R::From>(R::RELATION.name(), FollowDirection::Sources)
    }

    pub const fn decl(&self) -> FollowDecl {
        self.decl
    }

    const fn reaching<N: WorthEntity>(relation: &'static str, direction: FollowDirection) -> Self {
        Self {
            decl: FollowDecl {
                relation,
                direction,
                neighbor: N::NAME,
                neighbor_table: N::ENTITY.table(),
                neighbor_fields: N::FIELDS.len(),
            },
            subject: PhantomData,
        }
    }
}

impl<E> Clone for Follow<E> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<E> Copy for Follow<E> {}

impl<E> fmt::Debug for Follow<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.decl.fmt(f)
    }
}

impl<'a, E: WorthEntity> Row<'a, E> {
    /// The rows this row's `R` edges point at, as rows of `R::To`: their
    /// fields, their count and whether there is any. Refused unless the
    /// invariant lists [`Follow::targets::<R>()`](Follow::targets).
    pub fn targets<R: WorthRelation<From = E>>(&self) -> Result<ScopeRows<'a, R::To>, Error> {
        self.followed(R::RELATION.name(), FollowDirection::Targets)
    }

    /// The rows whose `R` edges point at this row, as rows of `R::From`.
    /// Refused unless the invariant lists
    /// [`Follow::sources::<R>()`](Follow::sources).
    pub fn sources<R: WorthRelation<To = E>>(&self) -> Result<ScopeRows<'a, R::From>, Error> {
        self.followed(R::RELATION.name(), FollowDirection::Sources)
    }
}
