//! Typed graph reads of a pinned snapshot: the rows one edge of a declared
//! relation away, whether one edge joins two rows, bounded walks and
//! reachability. Each is typed by the relation's endpoints, answered
//! through one disclosed view of the pinned commit, and returns rows as
//! the reader observes them. A row, or an edge, the reader may not see is
//! never entered nor counted: it answers exactly as one that is absent.

use std::collections::BTreeMap;
use std::marker::PhantomData;

use worth_id::EntityId;
use worth_query_decl::{
    Declares, Entity, EntityRef, Relation, WorthEntity, WorthProjection, WorthRelation,
};
use worth_relational::{EdgeDirection, ReadView, WalkLimit, Walked};

use super::PinnedSnapshot;
use crate::disclose::DisclosedEntity;
use crate::Error;

/// One declared relation joining rows of `E` in program `P`.
pub struct WalkRelation<P, E> {
    name: &'static str,
    marker: PhantomData<fn() -> (P, E)>,
}

impl<P, E: WorthEntity> WalkRelation<P, E> {
    pub fn of<R>() -> Self
    where
        R: WorthRelation<From = E, To = E>,
        P: Declares<Relation, R>,
    {
        Self {
            name: R::RELATION.name(),
            marker: PhantomData,
        }
    }
}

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

    /// Whether a visible row or component edge visit was left out.
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// Discloses every entity `walked` reached as a row of `E`, through
    /// the view that walked.
    fn disclosed(
        snapshot: (&crate::read::PinnedCore, &ReadView),
        walked: Walked,
    ) -> Result<Self, Error>
    where
        E: WorthEntity,
    {
        let (pin, view) = snapshot;
        let layout = pin.pinned()?.core.lowered.layout(E::ENTITY.table())?;
        let ids: Vec<_> = walked.steps().iter().map(|&(_, id)| id).collect();
        Self::from_rows(walked, crate::query::entities(view, layout, &ids)?)
    }

    pub(crate) fn from_rows(
        walked: Walked,
        rows: impl IntoIterator<Item = DisclosedEntity<E>>,
    ) -> Result<Self, Error> {
        let truncated = walked.truncated();
        let mut rows: BTreeMap<_, _> = rows.into_iter().map(|row| (row.entity(), row)).collect();
        let mut steps = Vec::with_capacity(walked.steps().len());
        for (distance, entity) in walked.into_steps() {
            // The walk entered only rows the view shows, so each discloses.
            steps.push((
                distance,
                rows.remove(&entity).ok_or(Error::NotFound(entity))?,
            ));
        }
        Ok(Self { steps, truncated })
    }
}

/// Disclosed adjacency lists sharing one projection per distinct target.
pub struct NeighborBatch<Src, M: WorthProjection> {
    by_source: BTreeMap<EntityRef<Src>, Vec<EntityRef<M::Of>>>,
    targets: Vec<EntityRef<M::Of>>,
    values: Vec<M>,
    truncated: bool,
}

impl<Src, M: WorthProjection> NeighborBatch<Src, M> {
    /// Targets of this source in entity order, empty for an unseen source.
    pub fn for_source(&self, src: EntityRef<Src>) -> &[EntityRef<M::Of>] {
        self.by_source.get(&src).map_or(&[], Vec::as_slice)
    }

    /// The sorted target references, ready for another hop.
    pub fn unique_targets(&self) -> &[EntityRef<M::Of>] {
        &self.targets
    }

    /// The projection shared by every source that reached this target.
    pub fn target(&self, id: EntityRef<M::Of>) -> Option<&M> {
        self.values.get(self.targets.binary_search(&id).ok()?)
    }

    /// Whether the bound omitted a visible source-target pair.
    pub fn truncated(&self) -> bool {
        self.truncated
    }
}

impl<P> PinnedSnapshot<P> {
    /// The visible component of `from`, including the root, across all
    /// supplied relations in both directions. Duplicate relations count
    /// once. Each visible adjacency visit costs one edge, including a
    /// return to an already visited row. A symmetric link between two
    /// rows costs four visits across both endpoints. An edge cutoff can leave the
    /// last level partial. Check [`Walk::truncated`] before using it as a
    /// complete component.
    #[inline]
    pub fn component<E: WorthEntity>(
        &self,
        from: EntityRef<E>,
        relations: &[WalkRelation<P, E>],
        rows: usize,
        edges: usize,
    ) -> Result<Walk<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner
            .component(from, &mut relations.iter().map(|r| r.name), rows, edges)
    }

    /// Outgoing adjacency in source then target order. The bound counts
    /// disclosed pairs across all sources, including shared targets.
    #[inline]
    pub fn neighbors_many<R, M>(
        &self,
        sources: &[EntityRef<R::From>],
        rows: usize,
    ) -> Result<NeighborBatch<R::From, M>, Error>
    where
        R: WorthRelation,
        M: WorthProjection<Of = R::To>,
        P: Declares<Relation, R>,
    {
        self.inner.neighbors_many::<R, M>(sources, rows)
    }

    /// Incoming adjacency with the same bound as [`Self::neighbors_many`].
    #[inline]
    pub fn neighbors_in_many<R, M>(
        &self,
        sources: &[EntityRef<R::To>],
        rows: usize,
    ) -> Result<NeighborBatch<R::To, M>, Error>
    where
        R: WorthRelation,
        M: WorthProjection<Of = R::From>,
        P: Declares<Relation, R>,
    {
        self.inner.neighbors_in_many::<R, M>(sources, rows)
    }

    /// The rows of `R`'s targets one edge out of `from`, `from` itself
    /// when it has an edge to itself, at most `rows` of them in `EntityId`
    /// order, each at distance 1. Empty when `from` is absent or invisible.
    #[inline]
    pub fn neighbors<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        rows: usize,
    ) -> Result<Walk<R::To>, Error>
    where
        P: Declares<Relation, R>,
    {
        self.inner.neighbors::<R>(from, rows)
    }

    /// The rows of `R`'s sources with an edge into `to`, as
    /// [`Self::neighbors`] answers the other way.
    #[inline]
    pub fn neighbors_in<R: WorthRelation>(
        &self,
        to: EntityRef<R::To>,
        rows: usize,
    ) -> Result<Walk<R::From>, Error>
    where
        P: Declares<Relation, R>,
    {
        self.inner.neighbors_in::<R>(to, rows)
    }

    /// Whether the reader sees an edge of `R` from `from` to `to`: `false`
    /// when either row, or the edge's own row of an identifiable relation,
    /// is absent or invisible, never telling which.
    #[inline]
    pub fn edge<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<bool, Error>
    where
        P: Declares<Relation, R>,
    {
        self.inner.edge::<R>(from, to)
    }

    /// The rows reachable from `from` over relation `R` in `direction`
    /// within `limit`, `from` itself at distance 0: breadth first, each
    /// row once however many paths reach it, in `(distance, EntityId)`
    /// order. Empty when `from` is absent or invisible.
    #[inline]
    pub fn walk<R>(
        &self,
        from: EntityRef<R::From>,
        direction: EdgeDirection,
        limit: WalkLimit,
    ) -> Result<Walk<R::From>, Error>
    where
        R: WorthRelation<To = <R as WorthRelation>::From>,
        P: Declares<Relation, R>,
    {
        self.inner.walk::<R>(from, direction, limit)
    }

    /// Whether `to` is reachable from `from` over relation `R`'s edges
    /// through rows and edges the reader may see.
    #[inline]
    pub fn reaches<R>(
        &self,
        from: EntityRef<R::From>,
        to: EntityRef<R::From>,
    ) -> Result<bool, Error>
    where
        R: WorthRelation<To = <R as WorthRelation>::From>,
        P: Declares<Relation, R>,
    {
        self.inner.reaches::<R>(from, to)
    }
}

impl crate::read::PinnedCore {
    fn component<E: WorthEntity>(
        &self,
        from: EntityRef<E>,
        relations: &mut dyn Iterator<Item = &'static str>,
        rows: usize,
        edges: usize,
    ) -> Result<Walk<E>, Error> {
        let pinned = self.pinned()?;
        let kinds = relations
            .map(|r| pinned.core.lowered.relation(r))
            .collect::<Result<Vec<_>, _>>()?;
        let layout = pinned.core.lowered.layout(E::ENTITY.table())?;
        let aspects: Vec<_> = layout.slots.iter().map(|slot| slot.aspect).collect();
        pinned.read(|view| {
            let (walked, fields) =
                view.component_fields(from.id(), &kinds, (rows, edges), &aspects)?;
            let every: Vec<_> = (0..aspects.len()).collect();
            let disclosed = crate::disclose::decode((layout, &every), fields)?;
            Walk::from_rows(
                walked,
                disclosed
                    .into_iter()
                    .map(|(row, slots)| DisclosedEntity::new(row.entity(), slots)),
            )
        })
    }

    pub(super) fn neighbors_many<R, M>(
        &self,
        sources: &[EntityRef<R::From>],
        rows: usize,
    ) -> Result<NeighborBatch<R::From, M>, Error>
    where
        R: WorthRelation,
        M: WorthProjection<Of = R::To>,
    {
        self.batch::<R, _, M>(sources, EdgeDirection::Out, rows, |_| Ok(()))
    }

    pub(super) fn neighbors_in_many<R, M>(
        &self,
        sources: &[EntityRef<R::To>],
        rows: usize,
    ) -> Result<NeighborBatch<R::To, M>, Error>
    where
        R: WorthRelation,
        M: WorthProjection<Of = R::From>,
    {
        self.batch::<R, _, M>(sources, EdgeDirection::In, rows, |_| Ok(()))
    }

    pub(super) fn batch<R: WorthRelation, S: WorthEntity, M: WorthProjection>(
        &self,
        sources: &[EntityRef<S>],
        direction: EdgeDirection,
        rows: usize,
        observe: impl Fn(&[EntityId]) -> Result<(), Error>,
    ) -> Result<NeighborBatch<S, M>, Error> {
        let pinned = self.pinned()?;
        let relation = pinned.core.lowered.relation(R::RELATION.name())?;
        let layout = pinned.core.lowered.layout(M::Of::ENTITY.table())?;
        pinned.read(|view| {
            let sources: Vec<_> = sources.iter().map(|id| id.id()).collect();
            let (pairs, truncated) = view.adjacent_many((relation, direction), &sources, rows)?;
            let mut by_source = BTreeMap::new();
            let mut ids = Vec::with_capacity(pairs.len());
            for (from, to) in pairs {
                by_source
                    .entry(EntityRef::new(from)?)
                    .or_insert_with(Vec::new)
                    .push(EntityRef::new(to)?);
                ids.push(to);
            }
            observe(&ids)?;
            let (targets, values) = crate::disclose::projected::<M>(view, layout, &ids)?
                .into_iter()
                .unzip();
            Ok(NeighborBatch {
                by_source,
                targets,
                values,
                truncated,
            })
        })
    }

    pub(super) fn neighbors<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        rows: usize,
    ) -> Result<Walk<R::To>, Error> {
        self.adjacent::<R, R::To>((from.id(), EdgeDirection::Out), rows)
    }

    pub(super) fn neighbors_in<R: WorthRelation>(
        &self,
        to: EntityRef<R::To>,
        rows: usize,
    ) -> Result<Walk<R::From>, Error> {
        self.adjacent::<R, R::From>((to.id(), EdgeDirection::In), rows)
    }

    pub(super) fn edge<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<bool, Error> {
        let relation = self.pinned()?.core.lowered.relation(R::RELATION.name())?;
        self.pinned()?
            .read(|view| Ok(view.related(relation, from.id(), to.id())?))
    }

    pub(super) fn walk<R>(
        &self,
        from: EntityRef<R::From>,
        direction: EdgeDirection,
        limit: WalkLimit,
    ) -> Result<Walk<R::From>, Error>
    where
        R: WorthRelation<To = <R as WorthRelation>::From>,
    {
        let relation = self.pinned()?.core.lowered.relation(R::RELATION.name())?;
        self.pinned()?.read(|view| {
            let walked = view.walk((relation, direction), &[from.id()], limit)?;
            Walk::disclosed((self, view), walked)
        })
    }

    pub(super) fn reaches<R>(
        &self,
        from: EntityRef<R::From>,
        to: EntityRef<R::From>,
    ) -> Result<bool, Error>
    where
        R: WorthRelation<To = <R as WorthRelation>::From>,
    {
        let relation = self.pinned()?.core.lowered.relation(R::RELATION.name())?;
        self.pinned()?
            .read(|view| Ok(view.reaches(relation, from.id(), to.id())?))
    }

    fn adjacent<R: WorthRelation, E: WorthEntity>(
        &self,
        (from, direction): (EntityId, EdgeDirection),
        rows: usize,
    ) -> Result<Walk<E>, Error> {
        let relation = self.pinned()?.core.lowered.relation(R::RELATION.name())?;
        self.pinned()?.read(|view| {
            let walked = view.adjacent((relation, direction), from, rows)?;
            Walk::disclosed((self, view), walked)
        })
    }
}
