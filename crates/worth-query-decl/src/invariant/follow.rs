//! Paths an invariant reads along: from each row of its scope, hop by hop
//! along declared relations, to the rows the hops compose to at the end.

use std::fmt;
use std::marker::PhantomData;

use worth_id::TableId;

use super::rows::{Row, ScopeRows};
use crate::{EntityDecl, Error, WorthEntity, WorthRelation};

/// The most hops a followed path takes; assembly refuses a longer one.
pub const MAX_FOLLOW_HOPS: usize = 4;

/// Which way an invariant follows a relation from its own rows.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum FollowDirection {
    /// To the targets of the row's own edges: `From -> To`.
    Targets,
    /// To the sources of the edges arriving at the row: `To <- From`.
    Sources,
}

/// One hop of a followed path as a program lists it: the relation's
/// persisted name, the direction, and the entity it reaches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FollowHop {
    relation: &'static str,
    direction: FollowDirection,
    /// The exact declaration of the entity the hop reaches.
    neighbor: EntityDecl,
}

impl FollowHop {
    pub const fn relation(&self) -> &'static str {
        self.relation
    }

    pub const fn direction(&self) -> FollowDirection {
        self.direction
    }

    /// The entity whose rows the hop reaches.
    pub const fn neighbor(&self) -> &'static str {
        self.neighbor.name()
    }

    /// The table of the rows the hop reaches.
    pub const fn neighbor_table(&self) -> TableId {
        self.neighbor.table()
    }

    /// The exact declaration of the entity the hop reaches.
    pub(crate) const fn reaches(&self) -> &EntityDecl {
        &self.neighbor
    }

    const fn targets<R: WorthRelation>() -> Self {
        Self::reaching::<R::To>(R::RELATION.name(), FollowDirection::Targets)
    }

    const fn sources<R: WorthRelation>() -> Self {
        Self::reaching::<R::From>(R::RELATION.name(), FollowDirection::Sources)
    }

    const fn reaching<N: WorthEntity>(relation: &'static str, direction: FollowDirection) -> Self {
        Self {
            relation,
            direction,
            neighbor: N::ENTITY,
        }
    }
}

/// A followed path as a program lists it, without its types: its hops in
/// order and the arity of the rows it reaches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FollowDecl {
    first: FollowHop,
    then: [Option<FollowHop>; MAX_FOLLOW_HOPS - 1],
    /// A hop was added past [`MAX_FOLLOW_HOPS`].
    overlong: bool,
    neighbor_fields: usize,
}

impl FollowDecl {
    /// The hops in order.
    pub fn hops(&self) -> impl Iterator<Item = FollowHop> + '_ {
        std::iter::once(self.first).chain(self.then.iter().flatten().copied())
    }

    /// How many hops the path keeps, plus one when it was declared with
    /// more than [`MAX_FOLLOW_HOPS`]: past the bound, only that it overran.
    pub fn depth(&self) -> usize {
        self.hops().count() + usize::from(self.overlong)
    }

    /// The entity whose rows the path reaches.
    pub fn neighbor(&self) -> &'static str {
        self.end().neighbor()
    }

    /// The table of the rows the path reaches.
    pub fn neighbor_table(&self) -> TableId {
        self.end().neighbor_table()
    }

    pub(super) const fn neighbor_fields(&self) -> usize {
        self.neighbor_fields
    }

    fn end(&self) -> FollowHop {
        self.hops().last().unwrap_or(self.first)
    }

    const fn start<N: WorthEntity>(first: FollowHop) -> Self {
        Self {
            first,
            then: [None; MAX_FOLLOW_HOPS - 1],
            overlong: false,
            neighbor_fields: N::FIELDS.len(),
        }
    }

    const fn then<N: WorthEntity>(self, hop: FollowHop) -> Self {
        let then = match self.then {
            [None, ..] => [Some(hop), None, None],
            [a @ Some(_), None, _] => [a, Some(hop), None],
            [a @ Some(_), b @ Some(_), None] => [a, b, Some(hop)],
            [Some(_), Some(_), Some(_)] => {
                return Self {
                    overlong: true,
                    ..self
                }
            }
        };
        Self {
            then,
            neighbor_fields: N::FIELDS.len(),
            ..self
        }
    }
}

/// A typed path from rows of `E` to the rows of `N` it reaches, one hop
/// per declared relation. Each hop joins the entity the path stands on to
/// the next, so a hop from the wrong entity does not compile; assembly
/// refuses a path past [`MAX_FOLLOW_HOPS`] hops. List it in
/// [`WorthInvariant::FOLLOWS`](crate::WorthInvariant::FOLLOWS) or
/// [`WorthGate::FOLLOWS`](crate::WorthGate::FOLLOWS) as
/// [`FollowPath::follow`]; an invariant reads it with [`Row::reached`], a
/// gate with [`Row::projected`].
pub struct FollowPath<E, N> {
    decl: FollowDecl,
    ends: PhantomData<fn() -> (E, N)>,
}

impl<E: WorthEntity> FollowPath<E, E> {
    /// Out of each row of `E` to the targets of its `R` edges.
    pub const fn targets<R: WorthRelation<From = E>>() -> FollowPath<E, R::To> {
        FollowPath::new(FollowDecl::start::<R::To>(FollowHop::targets::<R>()))
    }

    /// Back from each row of `E` to the sources of its incoming `R` edges.
    pub const fn sources<R: WorthRelation<To = E>>() -> FollowPath<E, R::From> {
        FollowPath::new(FollowDecl::start::<R::From>(FollowHop::sources::<R>()))
    }
}

impl<E: WorthEntity, N: WorthEntity> FollowPath<E, N> {
    /// The path, then out of each row it reaches along `R`.
    pub const fn then_targets<R: WorthRelation<From = N>>(self) -> FollowPath<E, R::To> {
        FollowPath::new(self.decl.then::<R::To>(FollowHop::targets::<R>()))
    }

    /// The path, then back from each row it reaches along `R`.
    pub const fn then_sources<R: WorthRelation<To = N>>(self) -> FollowPath<E, R::From> {
        FollowPath::new(self.decl.then::<R::From>(FollowHop::sources::<R>()))
    }

    /// The path as a rule lists it.
    pub const fn follow(self) -> Follow<E> {
        Follow {
            decl: self.decl,
            subject: PhantomData,
        }
    }

    const fn new(decl: FollowDecl) -> Self {
        Self {
            decl,
            ends: PhantomData,
        }
    }
}

impl<E, N> FollowPath<E, N> {
    pub(super) const fn decl(&self) -> FollowDecl {
        self.decl
    }
}

impl<E, N> Clone for FollowPath<E, N> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<E, N> Copy for FollowPath<E, N> {}

impl<E, N> fmt::Debug for FollowPath<E, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.decl.fmt(f)
    }
}

/// A path an invariant over rows of `E` reads along, listed in
/// [`WorthInvariant::FOLLOWS`](crate::WorthInvariant::FOLLOWS).
///
/// [`Follow::targets`] admits only a relation whose `From` is `E`, and
/// [`Follow::sources`] only one whose `To` is `E`, so a rule cannot follow
/// a relation from a table it does not join; a longer path is a
/// [`FollowPath`]. A self-relation such as `BlockedBy: Task -> Task` may
/// be followed both ways.
pub struct Follow<E> {
    decl: FollowDecl,
    subject: PhantomData<fn() -> E>,
}

impl<E: WorthEntity> Follow<E> {
    /// Follow `R` out of each row to the targets of its edges.
    pub const fn targets<R: WorthRelation<From = E>>() -> Self {
        FollowPath::targets::<R>().follow()
    }

    /// Follow `R` back from each row to the sources of its incoming edges.
    pub const fn sources<R: WorthRelation<To = E>>() -> Self {
        FollowPath::sources::<R>().follow()
    }

    pub const fn decl(&self) -> FollowDecl {
        self.decl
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
        self.reached(FollowPath::targets::<R>())
    }

    /// The rows whose `R` edges point at this row, as rows of `R::From`.
    /// Refused unless the invariant lists
    /// [`Follow::sources::<R>()`](Follow::sources).
    pub fn sources<R: WorthRelation<To = E>>(&self) -> Result<ScopeRows<'a, R::From>, Error> {
        self.reached(FollowPath::sources::<R>())
    }

    /// The rows this row reaches at the end of `path`, as rows of `N`, in
    /// id order: those its hops compose to, each once. Refused unless the
    /// invariant lists [`path.follow()`](FollowPath::follow).
    pub fn reached<N: WorthEntity>(
        &self,
        path: FollowPath<E, N>,
    ) -> Result<ScopeRows<'a, N>, Error> {
        self.followed(path.decl, false)
    }
}
