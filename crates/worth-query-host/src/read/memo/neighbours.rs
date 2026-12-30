use super::{Confined, Error};
use crate::read::NeighborBatch;
use worth_id::EntityId;
use worth_query_decl::{
    Declares, EntityRef, Relation, WorthEntity, WorthProjection, WorthRelation, WorthRow,
};
use worth_relational::EdgeDirection;
impl<P> Confined<'_, P> {
    /// Outgoing neighbor identities only, without reading any row fields.
    #[inline]
    pub fn neighbors<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        rows: usize,
    ) -> Result<Vec<EntityRef<R::To>>, Error>
    where
        P: Declares<Relation, R>,
    {
        self.inner.neighbors::<R>(from, rows)
    }

    /// Incoming neighbor identities only, in entity order.
    #[inline]
    pub fn neighbors_in<R: WorthRelation>(
        &self,
        to: EntityRef<R::To>,
        rows: usize,
    ) -> Result<Vec<EntityRef<R::From>>, Error>
    where
        P: Declares<Relation, R>,
    {
        self.inner.neighbors_in::<R>(to, rows)
    }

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

    /// Follow declared inputs and record each probe, including empty tails.
    #[must_use = "an incomplete traversal cannot establish absence"]
    #[inline]
    pub fn reaches<R: worth_query_decl::WorthReach>(
        &self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, Error>
    where
        P: Declares<worth_query_decl::Reach, R>,
    {
        self.inner.reaches::<R>(from, to)
    }
}

impl super::ConfinedCore<'_> {
    /// Adjacency requires the declared relation and both endpoint tables.
    /// The whole-table footprint tracks the relation's visible adjacency.
    fn admit_relation<R: WorthRelation>(
        &self,
        mut sources: impl Iterator<Item = EntityId>,
        projection: Option<(&'static str, &[usize])>,
    ) -> Result<(), Error> {
        if let Some((row, indices)) = projection {
            self.admit_fields(row, indices)?;
        }
        let admitted = self.dynamic
            || self.rows.is_none()
            || (self.relation == Some(R::ROW_NAME)
                && self
                    .rows
                    .is_some_and(|owners| sources.all(|id| owners.binary_search(&id).is_ok())));
        self.admit_source(R::ROW_NAME, admitted)?;
        self.admit_source(R::From::ROW_NAME, true)?;
        self.admit_source(R::To::ROW_NAME, true)
    }

    pub(super) fn neighbors<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        rows: usize,
    ) -> Result<Vec<EntityRef<R::To>>, Error> {
        self.neighbor_ids::<R, _>(from.id(), EdgeDirection::Out, rows)
    }

    pub(super) fn neighbors_in<R: WorthRelation>(
        &self,
        to: EntityRef<R::To>,
        rows: usize,
    ) -> Result<Vec<EntityRef<R::From>>, Error> {
        self.neighbor_ids::<R, _>(to.id(), EdgeDirection::In, rows)
    }

    fn neighbor_ids<R: WorthRelation, E: WorthEntity>(
        &self,
        owner: EntityId,
        direction: EdgeDirection,
        rows: usize,
    ) -> Result<Vec<EntityRef<E>>, Error> {
        self.call.read(|| {
            self.admit_relation::<R>(std::iter::once(owner), None)?;
            let pinned = self.snapshot.pinned()?;
            let kind = pinned.core.lowered.relation(R::ROW_NAME)?;
            self.call.evidence.borrow_mut().observe(
                pinned,
                worth_relational::RecordedRead::Neighbours {
                    relation: kind,
                    owner,
                    incoming: direction == EdgeDirection::In,
                    limit: rows,
                },
            );

            pinned.read(|view| {
                view.adjacent((kind, direction), owner, rows)?
                    .into_steps()
                    .into_iter()
                    .map(|(_, id)| Ok(EntityRef::new(id)?))
                    .collect()
            })
        })
    }

    fn neighbors_many<R, M>(
        &self,
        sources: &[EntityRef<R::From>],
        rows: usize,
    ) -> Result<NeighborBatch<R::From, M>, Error>
    where
        R: WorthRelation,
        M: WorthProjection<Of = R::To>,
    {
        self.batch::<R, _, M>(sources, EdgeDirection::Out, rows)
    }

    fn neighbors_in_many<R, M>(
        &self,
        sources: &[EntityRef<R::To>],
        rows: usize,
    ) -> Result<NeighborBatch<R::To, M>, Error>
    where
        R: WorthRelation,
        M: WorthProjection<Of = R::From>,
    {
        self.batch::<R, _, M>(sources, EdgeDirection::In, rows)
    }

    fn batch<R: WorthRelation, S: WorthEntity, M: WorthProjection>(
        &self,
        sources: &[EntityRef<S>],
        direction: EdgeDirection,
        rows: usize,
    ) -> Result<NeighborBatch<S, M>, Error> {
        let owners = || sources.iter().map(|id| id.id());
        self.call.read(|| {
            self.admit_relation::<R>(owners(), Some((M::Of::ROW_NAME, M::FIELDS)))?;
            self.snapshot
                .batch::<R, S, M>(sources, direction, rows, |targets| {
                    for &target in targets {
                        self.record(target, M::FIELDS.iter().copied());
                    }
                    self.batch_read::<M>(
                        R::ROW_NAME,
                        owners(),
                        direction == EdgeDirection::In,
                        rows,
                        targets.iter().copied(),
                    )
                })
        })
    }

    fn reaches<R: worth_query_decl::WorthReach>(
        &self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, Error> {
        self.call.read(|| {
            let pinned = self.snapshot.pinned()?;
            let plan = crate::schema::reach::<R>(pinned.core.program.parts().reaches)?;
            let allowed = (self.dynamic || self.rows.is_none()) && self.fields.is_none();
            self.admit_source(R::Over::ROW_NAME, allowed)?;
            for relation in R::REACH.along() {
                self.admit_source(relation.name(), allowed)?;
            }
            pinned.read(|view| {
                Ok(view.reaches(&plan, from.id(), to.id(), &mut |read| {
                    use worth_relational::{FieldSelection, ReachProbe, RecordedRead};
                    let observed = match read {
                        ReachProbe::Rank(row, rank) => RecordedRead::Row {
                            row,
                            aspects: FieldSelection::Fields([rank].into()),
                        },
                        ReachProbe::Outgoing(owner, relation, limit) => RecordedRead::Neighbours {
                            owner,
                            relation,
                            limit,
                            incoming: false,
                        },
                    };
                    self.call.evidence.borrow_mut().observe(pinned, observed)
                })?)
            })
        })
    }
}
