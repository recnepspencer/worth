//! The declared reading and the access checks for its direct footprint.
//! Nested demands add independent dependencies to the enclosing answer.

use worth_id::EntityId;
use worth_query_decl::{
    AllOpen, Declares, Entity, EntityRef, FieldId, RelationDecl, WorthEntity, WorthProjection,
    WorthRow,
};

use super::super::PinnedCore;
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
    pub(super) nested_trace: bool,
    pub(super) output: Option<(EntityId, usize)>,
    pub(super) inputs: &'a [u8],
    pub(super) seed: u64,
    pub(super) queries: bool,
    pub(super) dynamic: bool,
    pub(super) relation: Option<&'static str>,
    pub(super) rows: Option<&'a [EntityId]>,
}

impl<'a> Reading<'a> {
    /// Tracks the named rows for both [`crate::PinnedSnapshot::produce`] and
    /// [`Home::produce_persisted`](crate::Home::produce_persisted).
    /// Each seed observes presence and disclosure. Its authored fields
    /// become dependencies as the producer reads them. An empty slice
    /// permits no direct row reads unless dynamic reads are enabled.
    pub fn for_rows(inputs: &'a [u8], rows: &'a [EntityId]) -> Self {
        Self {
            nested_trace: false,
            output: None,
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
    /// Pass the declaration (for example, `Link::RELATION`).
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

    /// Admit all declared rows. Without a field ceiling, subscribe to all
    /// authored fields and declared relations across those tables.
    pub fn whole_tables(inputs: &'a [u8]) -> Self {
        Self {
            rows: None,
            ..Self::for_rows(inputs, &[])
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
    pub(super) inner: ConfinedCore<'s>,
    pub(super) program: std::marker::PhantomData<fn(P) -> P>,
}

#[derive(Clone, Copy)]
pub(super) struct ConfinedCore<'s> {
    pub(super) root: &'s PinnedCore,
    pub(super) call: &'s super::Call,
    pub(super) snapshot: &'s PinnedCore,
    pub(super) queries: bool,
    pub(super) dynamic: bool,
    pub(super) reading: &'static str,
    pub(super) reductions: &'static [worth_query_decl::ReductionDecl],
    pub(super) reads: &'static [&'static str],
    pub(super) relation: Option<&'static str>,
    /// The named rows as [`Reading::named_rows`] orders them.
    pub(super) rows: Option<&'s [EntityId]>,
    /// The fields of a declared field footprint, the only ones it reads.
    pub(super) fields: Option<&'static [FieldId]>,
}

impl<P> Confined<'_, P> {
    /// Optional full row, as in [`crate::PinnedSnapshot::get`].
    #[inline]
    pub fn get<E: AllOpen>(&self, id: EntityRef<E>) -> Result<Option<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.get::<E>(id)
    }

    /// Required full row, as in [`crate::PinnedSnapshot::row`].
    #[inline]
    pub fn row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<E, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.row::<E>(id)
    }

    /// Disclosed view, as in [`crate::PinnedSnapshot::view`].
    #[inline]
    pub fn view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.view::<E>(id)
    }

    #[inline]
    pub fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.exists::<E>(id)
    }

    /// Project the selected fields of a seeded or dynamically discovered row.
    /// Missing and withheld results have the same meaning as on the pin.
    #[inline]
    pub fn project<M: WorthProjection>(&self, id: EntityRef<M::Of>) -> Result<M, Error>
    where
        P: Declares<Entity, M::Of>,
    {
        self.inner.project::<M>(id)
    }

    /// Track every requested identity, including those omitted from the result.
    #[inline]
    pub fn project_many<M: WorthProjection>(
        &self,
        refs: &[EntityRef<M::Of>],
    ) -> Result<Vec<(EntityRef<M::Of>, M)>, Error>
    where
        P: Declares<Entity, M::Of>,
    {
        self.inner.project_many::<M>(refs)
    }
}

impl super::ConfinedCore<'_> {
    /// Refuses a read of `row` outside the footprint: an entity the
    /// producer does not declare, a row the reading did not name, or a
    /// full row under a field ceiling.
    pub(super) fn admit(&self, row: &'static str, entity: EntityId) -> Result<(), Error> {
        if self.fields.is_some() {
            return Err(Error::OutsideFootprint {
                reading: self.reading,
                row,
            });
        }
        self.admit_row(row, entity)
    }

    pub(super) fn admit_row(&self, row: &'static str, entity: EntityId) -> Result<(), Error> {
        let named = self.dynamic
            || self
                .rows
                .is_none_or(|rows| rows.binary_search(&entity).is_ok());
        self.admit_source(row, named)
    }

    pub(super) fn admit_fields(&self, row: &'static str, indices: &[usize]) -> Result<(), Error> {
        if let Some(fields) = self.fields
            && !indices
                .iter()
                .all(|&i| fields.iter().any(|f| f.row() == row && f.index() == i))
        {
            return Err(Error::OutsideFootprint {
                reading: self.reading,
                row,
            });
        }
        Ok(())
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

    fn get<E: AllOpen>(&self, id: EntityRef<E>) -> Result<Option<E>, Error> {
        self.call.read(|| {
            self.admit(E::ROW_NAME, id.id())?;
            self.observe_whole(id.id());
            self.snapshot.get(id)
        })
    }

    fn row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<E, Error> {
        self.call.read(|| {
            self.admit(E::ROW_NAME, id.id())?;
            self.observe_whole(id.id());
            self.snapshot.row(id)
        })
    }

    fn view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error> {
        self.call.read(|| {
            self.admit(E::ROW_NAME, id.id())?;
            self.observe_whole(id.id());
            self.snapshot.view(id)
        })
    }

    fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error> {
        self.call.read(|| {
            self.observe_fields(id.id(), &[])?;
            self.snapshot.exists(id)
        })
    }

    fn project<M: WorthProjection>(&self, id: EntityRef<M::Of>) -> Result<M, Error> {
        self.call.read(|| {
            self.observe_fields(id.id(), M::FIELDS)?;
            self.snapshot.project::<M>(id)
        })
    }

    fn project_many<M: WorthProjection>(
        &self,
        refs: &[EntityRef<M::Of>],
    ) -> Result<Vec<(EntityRef<M::Of>, M)>, Error> {
        self.call.read(|| {
            self.admit_source(M::Of::ROW_NAME, true)?;
            self.admit_fields(M::Of::ROW_NAME, M::FIELDS)?;
            for id in refs {
                self.observe_fields(id.id(), M::FIELDS)?;
            }
            self.snapshot.project_many::<M>(refs)
        })
    }
}
