//! Discovered reads use the same evidence union and release fence as nested calls.
use super::{Confined, Error};
use worth_id::EntityId;
use worth_query_decl::{
    BlobSlot, ClassChild, Declares, Entity, EntityRef, FieldRef, Relation, WorthEntity,
    WorthRelation, WorthRow,
};
use worth_relational::EdgeDirection;

impl<P> Confined<'_, P> {
    /// Disclosed row at a discovered identity, absent also when invisible.
    #[inline]
    pub fn row_dynamic<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<E::View>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.row_dynamic::<E>(id)
    }

    /// Track even an absent occurrence under this owner and semantic key.
    #[inline]
    pub fn class_child_keyed<E: ClassChild>(
        &self,
        owner: EntityRef<E::Owner>,
        key: &[u8],
    ) -> Result<Option<EntityRef<E>>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.class_child_keyed::<E>(owner, key)
    }

    /// Disclosed outgoing identities, including an empty prefix.
    #[inline]
    pub fn neighbors_dynamic<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        rows: usize,
    ) -> Result<Vec<EntityRef<R::To>>, Error>
    where
        P: Declares<Relation, R>,
    {
        self.inner.neighbors_dynamic::<R>(from, rows)
    }

    /// Disclosed incoming identities at a discovered endpoint.
    #[inline]
    pub fn neighbors_in_dynamic<R: WorthRelation>(
        &self,
        to: EntityRef<R::To>,
        rows: usize,
    ) -> Result<Vec<EntityRef<R::From>>, Error>
    where
        P: Declares<Relation, R>,
    {
        self.inner.neighbors_in_dynamic::<R>(to, rows)
    }

    /// Decode only within this production. No owned reader escapes, and
    /// the decoder never receives an attachment larger than max_bytes. A
    /// storage failure while it reads refuses the call, whatever it returns.
    #[inline]
    pub fn open_blob<E: WorthEntity, F: BlobSlot, const I: u16, T>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
        max_bytes: u64,
        decode: impl FnOnce(&mut dyn std::io::Read) -> Result<T, Error>,
    ) -> Result<Option<T>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner
            .open_blob::<E, F, I, T>(id, field, max_bytes, decode)
    }
}

impl super::ConfinedCore<'_> {
    fn track_row<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<(), Error> {
        self.admit_source(E::ROW_NAME, self.dynamic && self.fields.is_none())?;
        self.call.evidence.borrow_mut().observe(
            self.snapshot.pinned()?,
            worth_relational::RecordedRead::Row {
                row: id.id(),
                aspects: Default::default(),
            },
        );
        Ok(())
    }

    fn row_dynamic<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<E::View>, Error> {
        self.call.read(|| {
            self.track_row(id)?;
            self.record_row(id.id());
            self.snapshot
                .with_row(id, |row| row.map(|r| r.view()).transpose())
        })
    }

    fn class_child_keyed<E: ClassChild>(
        &self,
        owner: EntityRef<E::Owner>,
        key: &[u8],
    ) -> Result<Option<EntityRef<E>>, Error> {
        self.call.read(|| {
            let id = EntityRef::new(worth_relational::class_child_id(
                E::ENTITY.table(),
                owner.id(),
                key,
            ))?;
            self.track_row(id)?;
            Ok(self.snapshot.exists(id)?.then_some(id))
        })
    }

    fn neighbors_dynamic<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        rows: usize,
    ) -> Result<Vec<EntityRef<R::To>>, Error> {
        self.dynamic_ids::<R, _>(from.id(), false, rows)
    }

    fn neighbors_in_dynamic<R: WorthRelation>(
        &self,
        to: EntityRef<R::To>,
        rows: usize,
    ) -> Result<Vec<EntityRef<R::From>>, Error> {
        self.dynamic_ids::<R, _>(to.id(), true, rows)
    }

    fn dynamic_ids<R: WorthRelation, E: WorthEntity>(
        &self,
        owner: EntityId,
        incoming: bool,
        limit: usize,
    ) -> Result<Vec<EntityRef<E>>, Error> {
        self.call.read(|| {
            for row in [R::ROW_NAME, R::From::ROW_NAME, R::To::ROW_NAME] {
                self.admit_source(row, self.dynamic && self.fields.is_none())?;
            }
            let pinned = self.snapshot.pinned()?;
            self.call.evidence.borrow_mut().observe(
                pinned,
                worth_relational::RecordedRead::Neighbours {
                    relation: pinned.core.lowered.relation(R::ROW_NAME)?,
                    owner,
                    incoming,
                    limit,
                },
            );
            let direction = if incoming {
                EdgeDirection::In
            } else {
                EdgeDirection::Out
            };
            self.adjacent_ids::<R, E>(owner, direction, limit)
        })
    }

    fn open_blob<E: WorthEntity, F: BlobSlot, const I: u16, T>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
        max_bytes: u64,
        decode: impl FnOnce(&mut dyn std::io::Read) -> Result<T, Error>,
    ) -> Result<Option<T>, Error> {
        let opened = self.call.read(|| {
            if self.dynamic {
                self.track_row(id)?;
            } else {
                self.admit(E::ROW_NAME, Some(id.id()))?;
            }
            self.record(id.id(), [field.index()]);
            let Some(reader) = self.snapshot.open_blob(id, field)? else {
                return Ok(Ok(None));
            };
            // The caller's own bound, which the same bytes always pass.
            let mut reader = match Attachment::within(reader, max_bytes) {
                Ok(reader) => reader,
                Err(over) => return Ok(Err(over)),
            };
            let decoded = decode(&mut reader);
            // A failed read outranks whatever the decoder made of it.
            match reader.failed {
                Some(error) => Err(error.into()),
                None => decoded.map(Some).map(Ok),
            }
        })?;
        opened.inspect_err(|error| self.call.settled(error))
    }
}

/// An admitted attachment that remembers how its storage failed.
struct Attachment {
    reader: worth_store::BlobReader,
    failed: Option<worth_store::Error>,
}

impl Attachment {
    fn within(reader: worth_store::BlobReader, max_bytes: u64) -> Result<Self, Error> {
        if reader.len() > max_bytes {
            return Err(Error::Exec(worth_exec::Error::WorkCeilingReached {
                ceiling: max_bytes,
            }));
        }
        Ok(Self {
            reader,
            failed: None,
        })
    }
}

impl std::io::Read for Attachment {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let read = self.reader.read_some(out);
        Ok(read.inspect_err(|error| self.failed = Some(error.clone()))?)
    }
}
