use super::{Error, Reads};
use crate::read::NeighborBatch;
use worth_id::EntityId;
use worth_query_decl::lowering::{
    Declares, Relation, RowSelection, WorthEntity, WorthRelation, WorthRow,
};
use worth_query_decl::EntityRef;
use worth_relational::EdgeDirection;
/// The visible prefix of a one-hop identity traversal.
pub struct NeighborIds<E> {
    ids: Vec<EntityRef<E>>,
    truncated: bool,
}
impl<E> NeighborIds<E> {
    pub fn truncated(&self) -> bool {
        self.truncated
    }
    /// Use when only the bounded prefix matters.
    pub fn into_prefix(self) -> Vec<EntityRef<E>> {
        self.ids
    }
    /// Require every disclosed neighbor, refusing an incomplete traversal.
    pub fn complete(self) -> Result<Vec<EntityRef<E>>, Error> {
        if self.truncated {
            return Err(Error::unsupported(
                "neighbor_ids",
                "visible neighbors exceed the traversal limit",
            ));
        }
        Ok(self.ids)
    }
}

impl<P, W> Reads<'_, P, W> {
    /// Outgoing neighbor identities only, without reading any row fields.
    #[inline]
    pub fn neighbor_ids<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        rows: usize,
    ) -> Result<NeighborIds<R::To>, Error>
    where
        P: Declares<Relation, R>,
    {
        self.inner
            .neighbor_ids::<R, _>(from.id(), EdgeDirection::Out, rows)
    }

    /// Incoming neighbor identities only, in entity order.
    #[inline]
    pub fn neighbor_ids_in<R: WorthRelation>(
        &self,
        to: EntityRef<R::To>,
        rows: usize,
    ) -> Result<NeighborIds<R::From>, Error>
    where
        P: Declares<Relation, R>,
    {
        self.inner
            .neighbor_ids::<R, _>(to.id(), EdgeDirection::In, rows)
    }
}

impl super::Recording<'_> {
    /// Adjacency requires the declared relation and both endpoint tables.
    fn admit_relation<R: WorthRelation>(&self) -> Result<(), Error> {
        self.admit_source(R::ROW_NAME, true)?;
        self.admit_source(R::From::ROW_NAME, true)?;
        self.admit_source(R::To::ROW_NAME, true)
    }

    pub(crate) fn adjacent<R: WorthRelation, E: WorthEntity>(
        &self,
        owner: EntityId,
        direction: EdgeDirection,
        rows: usize,
    ) -> Result<crate::read::Walk<E>, Error> {
        self.call.read(|| {
            self.admit_relation::<R>()?;
            self.admit(E::ROW_NAME)?;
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
            let walked = pinned.read(|view| {
                let walked = view.adjacent((kind, direction), owner, rows)?;
                let layout = pinned.core.lowered.layout(E::ENTITY.table())?;
                let ids: Vec<_> = walked.steps().iter().map(|&(_, id)| id).collect();
                for &id in &ids {
                    self.observe_row(id, worth_relational::FieldSelection::Whole);
                    self.record_row(id);
                }
                let entities = crate::query::entities(view, layout, &ids)?;
                crate::read::Walk::from_rows(walked, entities)
            })?;
            Ok(walked)
        })
    }

    pub(super) fn neighbor_ids<R: WorthRelation, E: WorthEntity>(
        &self,
        owner: EntityId,
        direction: EdgeDirection,
        rows: usize,
    ) -> Result<NeighborIds<E>, Error> {
        self.call.read(|| {
            self.admit_relation::<R>()?;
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
                let walk = view.adjacent((kind, direction), owner, rows)?;
                let truncated = walk.truncated();
                let ids = walk
                    .into_steps()
                    .into_iter()
                    .map(|(_, id)| EntityRef::new(id))
                    .collect::<Result<_, _>>()?;
                Ok(NeighborIds { ids, truncated })
            })
        })
    }

    pub(crate) fn batch<R: WorthRelation, S: WorthEntity, M: RowSelection>(
        &self,
        sources: &[EntityRef<S>],
        direction: EdgeDirection,
        rows: usize,
    ) -> Result<NeighborBatch<S, M>, Error> {
        let owners = || sources.iter().map(|id| id.id());
        self.call.read(|| {
            self.admit_relation::<R>()?;
            self.admit_fields(M::Of::ROW_NAME, M::FIELDS)?;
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

    pub(crate) fn reaches<R: worth_query_decl::lowering::WorthReach>(
        &self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, Error> {
        self.call.read(|| {
            let pinned = self.snapshot.pinned()?;
            let plan = worth_query_settle::reach::<R>(pinned.core.program.parts().reaches)?;
            self.admit(R::Over::ROW_NAME)?;
            for relation in R::REACH.along() {
                self.admit(relation.name())?;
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
