//! Typed graph reads of a pinned snapshot: the rows one edge of a declared
//! relation away, whether one edge joins two rows, bounded walks and
//! reachability. Each is typed by the relation's endpoints, answered
//! through one disclosed view of the pinned commit, and returns rows as
//! the reader observes them. A row, or an edge, the reader may not see is
//! never entered nor counted: it answers exactly as one that is absent.

use std::collections::BTreeMap;

use worth_id::EntityId;
use worth_query_decl::lowering::{Declares, Entity, WorthEntity, WorthProjection, WorthRelation};
use worth_query_decl::EntityRef;
use worth_relational::{EdgeDirection, ReadView, WalkLimit, Walked};

use super::PinnedSnapshot;
use crate::disclose::DisclosedEntity;
use crate::Error;

pub(crate) use worth_query_runtime::{NeighborBatch, WalkRelation};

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
                rows.remove(&entity)
                    .ok_or(Error::not_found_entity(entity))?,
            ));
        }
        Ok(Self { steps, truncated })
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
    pub(crate) fn component_inner<E: WorthEntity>(
        &self,
        from: EntityRef<E>,
        relations: &[WalkRelation<P, E>],
        rows: usize,
        edges: usize,
    ) -> Result<Walk<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.component(
            from,
            &mut relations.iter().map(WalkRelation::name),
            rows,
            edges,
        )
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
        let aspects = layout.field_aspects();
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

    pub(crate) fn batch<R: WorthRelation, S: WorthEntity, M: WorthProjection>(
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
            Ok(NeighborBatch::new(by_source, targets, values, truncated))
        })
    }

    pub(crate) fn edge<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<bool, Error> {
        let relation = self.pinned()?.core.lowered.relation(R::RELATION.name())?;
        self.pinned()?
            .read(|view| Ok(view.related(relation, from.id(), to.id())?))
    }

    pub(crate) fn walk<R>(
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

    pub(crate) fn reaches<R: worth_query_decl::lowering::WorthReach>(
        &self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, Error> {
        let pin = self.pinned()?;
        let plan = worth_query_settle::reach::<R>(pin.core.program.parts().reaches)?;
        pin.read(|view| Ok(view.reaches(&plan, from.id(), to.id(), &mut |_| {})?))
    }

    pub(super) fn adjacent<R: WorthRelation, E: WorthEntity>(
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
