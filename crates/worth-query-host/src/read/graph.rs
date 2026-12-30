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
        snapshot: (&PinnedSnapshot<impl Sized>, &ReadView),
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
        let pinned = self.pinned()?;
        let kinds = relations
            .iter()
            .map(|r| pinned.core.lowered.relation(r.name))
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

    /// Outgoing adjacency in source then target order. The bound counts
    /// disclosed pairs across all sources, including shared targets.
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
        self.batch::<R, _, M>(sources, EdgeDirection::Out, rows, |_| Ok(()))
    }

    /// Incoming adjacency with the same bound as [`Self::neighbors_many`].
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

    /// The rows of `R`'s targets one edge out of `from`, `from` itself
    /// when it has an edge to itself, at most `rows` of them in `EntityId`
    /// order, each at distance 1. Empty when `from` is absent or invisible.
    pub fn neighbors<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        rows: usize,
    ) -> Result<Walk<R::To>, Error>
    where
        P: Declares<Relation, R>,
    {
        self.adjacent::<R, R::To>((from.id(), EdgeDirection::Out), rows)
    }

    /// The rows of `R`'s sources with an edge into `to`, as
    /// [`Self::neighbors`] answers the other way.
    pub fn neighbors_in<R: WorthRelation>(
        &self,
        to: EntityRef<R::To>,
        rows: usize,
    ) -> Result<Walk<R::From>, Error>
    where
        P: Declares<Relation, R>,
    {
        self.adjacent::<R, R::From>((to.id(), EdgeDirection::In), rows)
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
        P: Declares<Relation, R>,
    {
        let relation = self.pinned()?.core.lowered.relation(R::RELATION.name())?;
        self.pinned()?
            .read(|view| Ok(view.related(relation, from.id(), to.id())?))
    }

    /// The rows reachable from `from` over relation `R` in `direction`
    /// within `limit`, `from` itself at distance 0: breadth first, each
    /// row once however many paths reach it, in `(distance, EntityId)`
    /// order. Empty when `from` is absent or invisible.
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
        let relation = self.pinned()?.core.lowered.relation(R::RELATION.name())?;
        self.pinned()?.read(|view| {
            let walked = view.walk((relation, direction), &[from.id()], limit)?;
            Walk::disclosed((self, view), walked)
        })
    }

    /// Reachability within the declared owner's disclosed precedence graph.
    #[must_use = "an incomplete traversal cannot establish absence"]
    pub fn reaches<R: worth_query_decl::WorthReach>(
        &self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, Error>
    where
        P: Declares<worth_query_decl::Reach, R>,
    {
        let pin = self.pinned()?;
        let plan = crate::schema::reach::<R>(pin.core.program.parts().reaches)?;
        pin.read(|view| Ok(view.reaches(&plan, from.id(), to.id(), &mut |_| {})?))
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
