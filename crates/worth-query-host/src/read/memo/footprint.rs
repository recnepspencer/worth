//! A memoized reading's footprint and the confined reads that hold it to
//! it: a reading declares what it reads (its producer's entities, or only
//! the rows it names), and every read it makes outside that refuses. The
//! memo key carries the versions of exactly that footprint, so a reading
//! is reused precisely while what it may read is unchanged. A producer
//! declaring a field footprint (`memo(Entity::FIELD, ..)`) reads only
//! those fields, through [`Confined::field`]; its key carries their
//! versions alone, so an edit of any other field never moves it.

use worth_id::EntityId;
use worth_query_decl::{
    disclosed_slot, AllOpen, Declares, Disclosed, Entity, EntityRef, FieldId, FieldRef, FieldType,
    Query, Relation, RelationDecl, WorthEntity, WorthProjection, WorthQuery, WorthRelation,
    WorthRow,
};

use crate::query::QueryPage;
use crate::read::{NeighborBatch, PinnedSnapshot};
use crate::Error;

/// One memoized reading: the caller's inputs, the seed of a seeded
/// producer, and the rows it reads when it reads only some.
///
/// Prefer [`Reading::for_rows`] when the dependencies are known. Use
/// [`Reading::of`] for whole tables and [`Reading::self_contained_untracked`]
/// only for computations that need no snapshot data.
#[derive(Clone, Copy, Debug)]
pub struct Reading<'a> {
    pub(super) inputs: &'a [u8],
    pub(super) seed: u64,
    pub(super) relation: Option<&'static str>,
    pub(super) rows: Option<&'a [EntityId]>,
}

impl<'a> Reading<'a> {
    /// Tracks the named rows for both [`PinnedSnapshot::produce`] and
    /// [`Home::produce_persisted`](crate::Home::produce_persisted).
    /// Include every row the producer reads, and read it through [`Confined`].
    /// An empty slice permits no row reads and tracks no row changes.
    pub fn for_rows(inputs: &'a [u8], rows: &'a [EntityId]) -> Self {
        Self::of(inputs).rows(rows)
    }

    /// Tracks visible edges in either direction at these owners and the
    /// rows projected through them. Owners may also be read directly.
    /// Pass the declaration (for example, `Link::RELATION`). Supply
    /// additional recipe inputs with [`Self::inputs`].
    pub fn for_relation_owners(relation: RelationDecl, owners: &'a [EntityId]) -> Self {
        Self {
            relation: Some(relation.name()),
            ..Self::for_rows(&[], owners)
        }
    }

    /// Bind the caller's inputs to this reading's recipe.
    #[must_use]
    pub fn inputs(mut self, inputs: &'a [u8]) -> Self {
        self.inputs = inputs;
        self
    }

    /// Declares zero snapshot dependencies. Use only for pure computations
    /// such as geometry fully determined by the inputs and any declared seed.
    /// [`Confined`] refuses row and query reads. Capturing a snapshot or
    /// other mutable state can cause stale results to be reused.
    pub fn self_contained_untracked(inputs: &'a [u8]) -> Self {
        Self::for_rows(inputs, &[])
    }

    /// A reading of `inputs` over every entity its producer declares it
    /// reads: any change to one of those tables moves it.
    pub fn of(inputs: &'a [u8]) -> Self {
        Self {
            inputs,
            seed: 0,
            relation: None,
            rows: None,
        }
    }

    /// The seed a seeded producer runs with; part of the key.
    #[must_use]
    pub fn seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }

    /// Declares that the reading reads only `rows`: a change to any other
    /// row never moves it, and a read of any other row refuses.
    ///
    /// **Warning:** `.rows(&[])` tracks no rows. Use [`Reading::for_rows`]
    /// with the actual dependencies, or [`Reading::self_contained_untracked`]
    /// for a pure computation with no snapshot reads.
    #[must_use]
    pub fn rows(mut self, rows: &'a [EntityId]) -> Self {
        self.rows = Some(rows);
        self
    }
}

/// The reads a memoized producer makes: the snapshot's, refused outside
/// the reading's footprint.
pub struct Confined<'s, P> {
    pub(super) snapshot: &'s PinnedSnapshot<P>,
    pub(super) reading: &'static str,
    pub(super) reads: &'static [&'static str],
    pub(super) relation: Option<&'static str>,
    pub(super) rows: Option<&'s [EntityId]>,
    /// The fields of a declared field footprint, the only ones it reads.
    pub(super) fields: Option<&'static [FieldId]>,
}

impl<P> Confined<'_, P> {
    /// Refuses a read of `row` outside the footprint: an entity the
    /// producer does not declare, a row the reading did not name, or a
    /// read of more than one field under a declared field footprint.
    fn admit(&self, row: &'static str, entity: Option<EntityId>) -> Result<(), Error> {
        if self.fields.is_some() {
            return Err(Error::OutsideFootprint {
                reading: self.reading,
                row,
            });
        }
        self.admit_row(row, entity)
    }

    fn admit_row(&self, row: &'static str, entity: Option<EntityId>) -> Result<(), Error> {
        let declared = self.reads.contains(&row);
        let named = match (self.rows, entity) {
            (None, _) => true,
            (Some(rows), Some(entity)) => rows.contains(&entity),
            (Some(_), None) => false,
        };
        match declared && named {
            true => Ok(()),
            false => Err(Error::OutsideFootprint {
                reading: self.reading,
                row,
            }),
        }
    }

    /// Optional full row, as in [`PinnedSnapshot::get`].
    pub fn get<E: AllOpen>(&self, id: EntityRef<E>) -> Result<Option<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.admit(E::ROW_NAME, Some(id.id()))?;
        self.snapshot.get(id)
    }

    /// Required full row, as in [`PinnedSnapshot::row`].
    pub fn row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<E, Error>
    where
        P: Declares<Entity, E>,
    {
        self.admit(E::ROW_NAME, Some(id.id()))?;
        self.snapshot.row(id)
    }

    /// Disclosed view, as in [`PinnedSnapshot::view`].
    pub fn view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error>
    where
        P: Declares<Entity, E>,
    {
        self.admit(E::ROW_NAME, Some(id.id()))?;
        self.snapshot.view(id)
    }

    pub fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error>
    where
        P: Declares<Entity, E>,
    {
        self.admit(E::ROW_NAME, Some(id.id()))?;
        self.snapshot.exists(id)
    }

    /// Project only declared rows. A field-only footprint cannot observe
    /// whether a row with all projected fields absent exists.
    pub fn project_many<M: WorthProjection>(
        &self,
        refs: &[EntityRef<M::Of>],
    ) -> Result<Vec<(EntityRef<M::Of>, M)>, Error>
    where
        P: Declares<Entity, M::Of>,
    {
        for id in refs {
            self.admit(M::Of::ROW_NAME, Some(id.id()))?;
        }
        self.snapshot.project_many::<M>(refs)
    }

    /// Adjacency requires the declared relation and both endpoint tables.
    /// The whole-table footprint tracks the relation's visible adjacency.
    fn admit_relation<R: WorthRelation>(
        &self,
        mut sources: impl Iterator<Item = EntityId>,
    ) -> Result<(), Error> {
        if let Some(name) = self.relation {
            let declared = [R::ROW_NAME, R::From::ROW_NAME, R::To::ROW_NAME];
            if name == R::ROW_NAME
                && self.fields.is_none()
                && declared.iter().all(|row| self.reads.contains(row))
                && self
                    .rows
                    .is_some_and(|owners| sources.all(|id| owners.contains(&id)))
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
        self.admit_relation::<R>(sources.iter().map(|id| id.id()))?;
        self.snapshot.neighbors_many::<R, M>(sources, rows)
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
        self.admit_relation::<R>(sources.iter().map(|id| id.id()))?;
        self.snapshot.neighbors_in_many::<R, M>(sources, rows)
    }

    /// The first page of query `Q`, for a reading over whole tables.
    pub fn query<Q: WorthQuery>(&self, query: Q) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.admit(Q::QUERY.from(), None)?;
        self.snapshot.query(query)
    }

    /// Field `field` of row `id` as the reader is disclosed it: one field
    /// aspect read. Under a declared field footprint only its fields are
    /// read, and the memo moves only when they change. A row that does not
    /// exist, or that the reader may not see, reads every field as absent.
    pub fn field<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<Disclosed<T>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.admit_row(E::ROW_NAME, Some(id.id()))?;
        if (self.fields).is_some_and(|fields| !fields.contains(&field.id())) {
            return Err(Error::OutsideFootprint {
                reading: self.reading,
                row: E::ROW_NAME,
            });
        }
        let slot = self.snapshot.disclosed_field(id, field.index())?;
        Ok(disclosed_slot(slot.as_ref(), field.name())?)
    }
}

/// A visible neighbor supplies projected fields to the opposite endpoint.
/// Removed edges already moved both owners in the adjacency diff.
pub(super) fn projected_changes(
    view: &worth_relational::ReadView,
    kind: u32,
    changed: &mut std::collections::BTreeSet<super::Cell>,
) -> Result<bool, Error> {
    use super::Cell;
    use worth_relational::WalkDirection;
    let rows: std::collections::BTreeSet<_> = changed
        .iter()
        .filter_map(|cell| match cell {
            Cell::Field(row, _) => Some(*row),
            Cell::Adjacency(_) | Cell::Incident(_, _) => None,
        })
        .collect();
    let mut remaining = super::DIFF_LIMIT.saturating_sub(changed.len());
    let relation = view.schema().relation(kind)?;
    for (table, direction) in [
        (relation.from(), WalkDirection::Out),
        (relation.to(), WalkDirection::In),
    ] {
        let sources: Vec<_> = rows
            .iter()
            .copied()
            .filter(|id| id.table() == table)
            .collect();
        if !sources.is_empty() {
            let (pairs, truncated) = view.adjacent_many((kind, direction), &sources, remaining)?;
            if truncated {
                return Ok(false);
            }
            remaining -= pairs.len();
            changed.extend(
                pairs
                    .into_iter()
                    .map(|(_, owner)| Cell::Incident(kind, owner)),
            );
        }
    }
    Ok(true)
}
