use super::{Confined, Error};
use crate::read::NeighborBatch;
use worth_id::EntityId;
use worth_query_decl::{
    Declares, EntityRef, Relation, WorthEntity, WorthProjection, WorthRelation, WorthRow,
};
use worth_relational::WalkDirection;
impl<P> Confined<'_, P> {
    /// Adjacency requires the declared relation and both endpoint tables.
    /// The whole-table footprint tracks the relation's visible adjacency.
    fn admit_relation<R: WorthRelation>(
        &self,
        mut sources: impl Iterator<Item = EntityId>,
        projection: Option<(&'static str, &[usize])>,
    ) -> Result<(), Error> {
        if let (Some(fields), Some((row, indices))) = (self.fields, projection)
            && !indices
                .iter()
                .all(|&index| fields.iter().any(|f| f.row() == row && f.index() == index))
        {
            return Err(Error::OutsideFootprint {
                reading: self.reading,
                row,
            });
        }
        if let Some(name) = self.relation {
            let declared = [R::ROW_NAME, R::From::ROW_NAME, R::To::ROW_NAME];
            if !self.call.suspended.get()
                && name == R::ROW_NAME
                && declared.iter().all(|row| self.reads.contains(row))
                && self
                    .rows
                    .is_some_and(|owners| sources.all(|id| owners.binary_search(&id).is_ok()))
            {
                return Ok(());
            }
            return Err(Error::OutsideFootprint {
                reading: self.reading,
                row: R::ROW_NAME,
            });
        }
        self.admit(R::ROW_NAME, None)?;
        self.admit(R::From::ROW_NAME, None)?;
        self.admit(R::To::ROW_NAME, None)
    }

    /// Outgoing neighbor identities only, without reading any row fields.
    pub fn neighbors<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        rows: usize,
    ) -> Result<Vec<EntityRef<R::To>>, Error>
    where
        P: Declares<Relation, R>,
    {
        self.neighbor_ids::<R, _>(from.id(), WalkDirection::Out, rows)
    }

    /// Incoming neighbor identities only, in entity order.
    pub fn neighbors_in<R: WorthRelation>(
        &self,
        to: EntityRef<R::To>,
        rows: usize,
    ) -> Result<Vec<EntityRef<R::From>>, Error>
    where
        P: Declares<Relation, R>,
    {
        self.neighbor_ids::<R, _>(to.id(), WalkDirection::In, rows)
    }

    fn neighbor_ids<R: WorthRelation, E: WorthEntity>(
        &self,
        owner: EntityId,
        direction: WalkDirection,
        rows: usize,
    ) -> Result<Vec<EntityRef<E>>, Error> {
        self.call.read(|| {
            self.admit_relation::<R>(std::iter::once(owner), None)?;
            let pinned = self.snapshot.pinned()?;
            self.call.evidence.borrow_mut().observe(
                pinned,
                worth_relational::RecordedRead::Neighbours {
                    relation: pinned.core.lowered.relation(R::ROW_NAME)?,
                    owner,
                    incoming: direction == WalkDirection::In,
                    limit: rows,
                },
            );
            self.adjacent_ids::<R, E>(owner, direction, rows)
        })
    }

    pub(super) fn adjacent_ids<R: WorthRelation, E: WorthEntity>(
        &self,
        owner: EntityId,
        direction: WalkDirection,
        rows: usize,
    ) -> Result<Vec<EntityRef<E>>, Error> {
        let pinned = self.snapshot.pinned()?;
        let kind = pinned.core.lowered.relation(R::RELATION.name())?;
        pinned.read(|view| {
            view.adjacent((kind, direction), owner, rows)?
                .into_steps()
                .into_iter()
                .map(|(_, id)| Ok(EntityRef::new(id)?))
                .collect()
        })
    }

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
        self.call.read(|| {
            self.admit_relation::<R>(
                sources.iter().map(|id| id.id()),
                Some((M::Of::ROW_NAME, M::FIELDS)),
            )?;
            let batch = self.snapshot.neighbors_many::<R, M>(sources, rows)?;
            for target in batch.unique_targets() {
                self.record(target.id(), M::FIELDS.iter().copied());
            }
            self.batch_read::<M>(
                R::ROW_NAME,
                sources.iter().map(|id| id.id()),
                false,
                rows,
                batch.unique_targets().iter().map(|id| id.id()),
            )?;
            Ok(batch)
        })
    }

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
        self.call.read(|| {
            self.admit_relation::<R>(
                sources.iter().map(|id| id.id()),
                Some((M::Of::ROW_NAME, M::FIELDS)),
            )?;
            let batch = self.snapshot.neighbors_in_many::<R, M>(sources, rows)?;
            for target in batch.unique_targets() {
                self.record(target.id(), M::FIELDS.iter().copied());
            }
            self.batch_read::<M>(
                R::ROW_NAME,
                sources.iter().map(|id| id.id()),
                true,
                rows,
                batch.unique_targets().iter().map(|id| id.id()),
            )?;
            Ok(batch)
        })
    }
}
