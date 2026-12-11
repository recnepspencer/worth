//! Typed graph reads of a pinned snapshot: the rows one edge of a declared
//! relation away, whether one edge joins two rows, bounded walks and
//! reachability. Each is typed by the relation's endpoints, answered
//! through one disclosed view of the pinned commit, and returns rows as
//! the reader observes them. A row, or an edge, the reader may not see is
//! never entered nor counted: it answers exactly as one that is absent.

use worth_id::EntityId;
use worth_query_decl::{Declares, EntityRef, WorthEntity, WorthRelation};
use worth_relational::{ReadView, WalkDirection, WalkLimit, Walked};

use super::PinnedSnapshot;
use crate::disclose::{disclose_row, DisclosedEntity};
use crate::Error;

/// The rows a bounded graph read reached, as the reader observes them:
/// each with its distance in edges from where the read began, in
/// `(distance, EntityId)` order.
pub struct Walk<E> {
    steps: Vec<(usize, DisclosedEntity<E>)>,
    truncated: bool,
}

impl<E> Walk<E> {
    pub fn steps(&self) -> &[(usize, DisclosedEntity<E>)] {
        &self.steps
    }

    pub fn into_steps(self) -> Vec<(usize, DisclosedEntity<E>)> {
        self.steps
    }

    /// The rows reached, without their distances.
    pub fn rows(&self) -> impl Iterator<Item = &DisclosedEntity<E>> {
        self.steps.iter().map(|(_, row)| row)
    }

    /// Whether the row bound left out a row within the depth bound: the
    /// rows reached are then the first ones of the whole answer, in order.
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// Discloses every entity `walked` reached as a row of `E`, through
    /// the view that walked.
    fn disclosed(
        snapshot: (&PinnedSnapshot<impl Sized>, &ReadView),
        walked: Walked,
    ) -> Result<Self, Error>
    where
        E: WorthEntity,
    {
        let (pin, view) = snapshot;
        let layout = pin.pinned().core.lowered.layout(E::ENTITY.table())?;
        let truncated = walked.truncated();
        let mut steps = Vec::with_capacity(walked.steps().len());
        for (distance, entity) in walked.into_steps() {
            // The walk entered only rows the view shows, so each discloses.
            let (_, slots) = disclose_row(view, layout, entity)?.ok_or(Error::NotFound(entity))?;
            steps.push((distance, DisclosedEntity::new(entity, slots)));
        }
        Ok(Self { steps, truncated })
    }
}

impl<P> PinnedSnapshot<P> {
    /// The rows of `R`'s targets one edge out of `from`, `from` itself
    /// when it has an edge to itself, at most `rows` of them in `EntityId`
    /// order, each at distance 1. Empty when `from` is absent or invisible.
    pub fn neighbors<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        rows: usize,
    ) -> Result<Walk<R::To>, Error>
    where
        P: Declares<R>,
    {
        self.adjacent::<R, R::To>((from.id(), WalkDirection::Out), rows)
    }

    /// The rows of `R`'s sources with an edge into `to`, as
    /// [`Self::neighbors`] answers the other way.
    pub fn neighbors_in<R: WorthRelation>(
        &self,
        to: EntityRef<R::To>,
        rows: usize,
    ) -> Result<Walk<R::From>, Error>
    where
        P: Declares<R>,
    {
        self.adjacent::<R, R::From>((to.id(), WalkDirection::In), rows)
    }

    /// Whether the reader sees an edge of `R` from `from` to `to`: `false`
    /// when either row, or the edge's own row of an identifiable relation,
    /// is absent or invisible, never telling which.
    pub fn edge<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<bool, Error>
    where
        P: Declares<R>,
    {
        let relation = self.pinned().core.lowered.relation(R::RELATION.name())?;
        Ok(self
            .pinned()
            .view()?
            .related(relation, from.id(), to.id())?)
    }

    /// The rows reachable from `from` over relation `R` in `direction`
    /// within `limit`, `from` itself at distance 0: breadth first, each
    /// row once however many paths reach it, in `(distance, EntityId)`
    /// order. Empty when `from` is absent or invisible.
    pub fn walk<R>(
        &self,
        from: EntityRef<R::From>,
        direction: WalkDirection,
        limit: WalkLimit,
    ) -> Result<Walk<R::From>, Error>
    where
        R: WorthRelation<To = <R as WorthRelation>::From>,
        P: Declares<R>,
    {
        let relation = self.pinned().core.lowered.relation(R::RELATION.name())?;
        let view = self.pinned().view()?;
        let walked = view.walk((relation, direction), &[from.id()], limit)?;
        Walk::disclosed((self, &view), walked)
    }

    /// Whether `to` is reachable from `from` over relation `R`'s edges
    /// through rows and edges the reader may see.
    pub fn reaches<R>(
        &self,
        from: EntityRef<R::From>,
        to: EntityRef<R::From>,
    ) -> Result<bool, Error>
    where
        R: WorthRelation<To = <R as WorthRelation>::From>,
        P: Declares<R>,
    {
        let relation = self.pinned().core.lowered.relation(R::RELATION.name())?;
        Ok(self
            .pinned()
            .view()?
            .reaches(relation, from.id(), to.id())?)
    }

    fn adjacent<R: WorthRelation, E: WorthEntity>(
        &self,
        (from, direction): (EntityId, WalkDirection),
        rows: usize,
    ) -> Result<Walk<E>, Error> {
        let relation = self.pinned().core.lowered.relation(R::RELATION.name())?;
        let view = self.pinned().view()?;
        let walked = view.adjacent((relation, direction), from, rows)?;
        Walk::disclosed((self, &view), walked)
    }
}
