//! The declared reading and the access checks for its direct footprint.
//! Nested demands add independent dependencies to the enclosing answer.

use worth_id::EntityId;
use worth_query_decl::{
    disclosed_slot, AllOpen, Declares, Disclosed, Entity, EntityRef, FieldId, FieldRef, FieldType,
    Relation, RelationDecl, WorthEntity, WorthProjection, WorthRelation, WorthRow,
};
use worth_relational::WalkDirection;

use crate::read::{NeighborBatch, PinnedSnapshot};
use crate::Error;

/// One memoized reading: the caller's inputs, the seed of a seeded
/// producer, and the rows it reads when it reads only some.
///
/// Prefer [`Reading::for_rows`] when the dependencies are known. Use
/// [`Reading::whole_tables`] for whole tables and
/// [`Reading::self_contained_untracked`] only for computations that need no
/// snapshot data. [`Reading::with_queries`] can add predicate dependencies
/// without narrowing a reading's direct footprint.
#[derive(Clone, Copy, Debug)]
pub struct Reading<'a> {
    pub(super) inputs: &'a [u8],
    pub(super) seed: u64,
    pub(super) queries: bool,
    pub(super) dynamic: bool,
    pub(super) relation: Option<&'static str>,
    pub(super) rows: Option<&'a [EntityId]>,
}

impl<'a> Reading<'a> {
    /// Tracks the named rows for both [`PinnedSnapshot::produce`] and
    /// [`Home::produce_persisted`](crate::Home::produce_persisted).
    /// Include every row the producer reads directly through [`Confined`].
    /// An empty slice permits no direct row reads.
    pub fn for_rows(inputs: &'a [u8], rows: &'a [EntityId]) -> Self {
        Self {
            inputs,
            seed: 0,
            queries: false,
            dynamic: false,
            relation: None,
            rows: Some(rows),
        }
    }

    /// Tracks visible edges in either direction at these owners and the
    /// rows projected through them. Owners may also be read directly.
    /// Pass the declaration (for example, `Link::RELATION`). Supply
    /// ID-only reads are always available on admitted endpoints. A field
    /// footprint restricts projected neighbors to its declared fields. Pass
    /// additional recipe inputs with [`Self::inputs`].
    pub fn for_relation_owners(relation: RelationDecl, owners: &'a [EntityId]) -> Self {
        Self {
            relation: Some(relation.name()),
            ..Self::for_rows(&[], owners)
        }
    }

    /// Also track spatial probes and declared queries on the producer's
    /// entities. Each predicate covers all its disclosed matches, including
    /// future entries. Bind variable operands in the recipe inputs.
    /// Direct row, field and relation permissions stay unchanged.
    #[must_use]
    pub fn with_queries(mut self) -> Self {
        self.queries = self.rows.is_some();
        self
    }

    /// Permit discovered rows and incident ranges only on the producer's
    /// declared read set. Field-only declarations cannot opt into full rows.
    #[must_use]
    pub fn with_dynamic_reads(mut self) -> Self {
        self.dynamic = self.rows.is_some();
        self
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
    pub fn whole_tables(inputs: &'a [u8]) -> Self {
        Self {
            inputs,
            seed: 0,
            queries: false,
            dynamic: false,
            relation: None,
            rows: None,
        }
    }

    /// The rows this reading names, ascending and once each: the canonical
    /// form its admission searches and its dependents record.
    pub(super) fn named_rows(&self) -> Option<Vec<EntityId>> {
        self.rows.map(|rows| {
            let mut rows = rows.to_vec();
            rows.sort_unstable();
            rows.dedup();
            rows
        })
    }

    /// The seed a seeded producer runs with; part of the key.
    #[must_use]
    pub fn seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }
}

/// The reads a memoized producer makes: the snapshot's, refused outside
/// the reading's footprint.
pub struct Confined<'s, P> {
    pub(super) root: &'s PinnedSnapshot<P>,
    pub(super) call: &'s super::Call,
    pub(super) snapshot: &'s PinnedSnapshot<P>,
    pub(super) queries: bool,
    pub(super) dynamic: bool,
    pub(super) reading: &'static str,
    pub(super) reads: &'static [&'static str],
    pub(super) relation: Option<&'static str>,
    /// The named rows as [`Reading::named_rows`] orders them.
    pub(super) rows: Option<&'s [EntityId]>,
    /// The fields of a declared field footprint, the only ones it reads.
    pub(super) fields: Option<&'static [FieldId]>,
}

impl<P> Confined<'_, P> {
    /// Refuses a read of `row` outside the footprint: an entity the
    /// producer does not declare, a row the reading did not name, or a
    /// read of more than one field under a declared field footprint.
    pub(super) fn admit(&self, row: &'static str, entity: Option<EntityId>) -> Result<(), Error> {
        if self.fields.is_some() {
            return Err(Error::OutsideFootprint {
                reading: self.reading,
                row,
            });
        }
        self.admit_row(row, entity)
    }

    pub(super) fn admit_row(
        &self,
        row: &'static str,
        entity: Option<EntityId>,
    ) -> Result<(), Error> {
        let named = match (self.rows, entity) {
            (None, _) => true,
            (Some(rows), Some(entity)) => rows.binary_search(&entity).is_ok(),
            (Some(_), None) => false,
        };
        self.admit_source(row, named)
    }

    pub(super) fn admit_query(&self, row: &'static str) -> Result<(), Error> {
        self.admit_source(
            row,
            self.fields.is_none() && (self.queries || self.rows.is_none()),
        )
    }

    pub(super) fn admit_source(&self, row: &'static str, allowed: bool) -> Result<(), Error> {
        match allowed && self.reads.contains(&row) && !self.call.suspended.get() {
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
        self.call.read(|| {
            self.admit(E::ROW_NAME, Some(id.id()))?;
            self.snapshot.get(id)
        })
    }

    /// Required full row, as in [`PinnedSnapshot::row`].
    pub fn row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<E, Error>
    where
        P: Declares<Entity, E>,
    {
        self.call.read(|| {
            self.admit(E::ROW_NAME, Some(id.id()))?;
            self.snapshot.row(id)
        })
    }

    /// Disclosed view, as in [`PinnedSnapshot::view`].
    pub fn view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error>
    where
        P: Declares<Entity, E>,
    {
        self.call.read(|| {
            self.admit(E::ROW_NAME, Some(id.id()))?;
            self.snapshot.view(id)
        })
    }

    pub fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error>
    where
        P: Declares<Entity, E>,
    {
        self.call.read(|| {
            self.admit(E::ROW_NAME, Some(id.id()))?;
            self.snapshot.exists(id)
        })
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
        self.call.read(|| {
            for id in refs {
                self.admit(M::Of::ROW_NAME, Some(id.id()))?;
            }
            self.snapshot.project_many::<M>(refs)
        })
    }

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
            self.adjacent_ids::<R, E>(owner, direction, rows)
        })
    }

    pub(super) fn adjacent_ids<R: WorthRelation, E: WorthEntity>(
        &self,
        owner: EntityId,
        direction: WalkDirection,
        rows: usize,
    ) -> Result<Vec<EntityRef<E>>, Error> {
        let pinned = self.snapshot.pinned();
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
            self.snapshot.neighbors_many::<R, M>(sources, rows)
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
            self.snapshot.neighbors_in_many::<R, M>(sources, rows)
        })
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
        self.call.read(|| {
            self.admit_row(E::ROW_NAME, Some(id.id()))?;
            if (self.fields).is_some_and(|fields| !fields.contains(&field.id())) {
                return Err(Error::OutsideFootprint {
                    reading: self.reading,
                    row: E::ROW_NAME,
                });
            }
            let slot = self.snapshot.disclosed_field(id, field.index())?;
            Ok(disclosed_slot(slot.as_ref(), field.name())?)
        })
    }
}
