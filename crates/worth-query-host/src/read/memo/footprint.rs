//! A memoized reading's footprint and the confined reads that hold it to
//! it: a reading declares what it reads (its producer's entities, or only
//! the rows it names), and every read it makes outside that refuses. The
//! memo key carries the versions of exactly that footprint, so a reading
//! is reused precisely while what it may read is unchanged.

use worth_id::EntityId;
use worth_query_decl::{Declares, EntityRef, WorthEntity, WorthQuery};

use crate::disclose::DisclosedEntity;
use crate::query::QueryPage;
use crate::read::{PinnedSnapshot, ReadAccess};
use crate::Error;

/// One memoized reading: the caller's inputs, the seed of a seeded
/// producer, and the rows it reads when it reads only some.
#[derive(Clone, Copy, Debug)]
pub struct Reading<'a> {
    pub(super) inputs: &'a [u8],
    pub(super) seed: u64,
    pub(super) rows: Option<&'a [EntityId]>,
}

impl<'a> Reading<'a> {
    /// A reading of `inputs` over every entity its producer declares it
    /// reads: any change to one of those tables moves it.
    pub fn of(inputs: &'a [u8]) -> Self {
        Self {
            inputs,
            seed: 0,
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
    pub(super) rows: Option<&'s [EntityId]>,
}

impl<P> Confined<'_, P> {
    /// Refuses a read of `row` outside the footprint: an entity the
    /// producer does not declare, or a row the reading did not name.
    fn admit(&self, row: &'static str, entity: Option<EntityId>) -> Result<(), Error> {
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

    /// Row `id` in full, as [`ReadAccess::get`] reads it.
    pub fn get<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E, Error>
    where
        P: Declares<E>,
    {
        self.admit(E::NAME, Some(id.id()))?;
        self.snapshot.get(id)
    }

    /// Row `id` field by field, as [`ReadAccess::read`] reads it.
    pub fn read<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<DisclosedEntity<E>, Error>
    where
        P: Declares<E>,
    {
        self.admit(E::NAME, Some(id.id()))?;
        self.snapshot.read(id)
    }

    pub fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error>
    where
        P: Declares<E>,
    {
        self.admit(E::NAME, Some(id.id()))?;
        self.snapshot.exists(id)
    }

    /// The first page of query `Q`, for a reading over whole tables.
    pub fn query<Q: WorthQuery>(&self, query: Q) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Q>,
    {
        self.admit(Q::QUERY.from(), None)?;
        self.snapshot.query(query)
    }
}
