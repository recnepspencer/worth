//! An attachment is decoded inside the recipe that reads it.
use super::{Confined, Error};
use worth_query_decl::lowering::{Declares, Entity, FieldRef, WorthEntity};
use worth_query_decl::{lowering::BlobSlot, EntityRef};

impl<P, W> Confined<'_, P, W> {
    /// Decode only within this recipe. No owned reader escapes, and
    /// the decoder never receives an attachment larger than max_bytes. A
    /// storage failure while it reads refuses the call, whatever it returns.
    #[inline]
    pub fn decode_blob<E: WorthEntity, F: BlobSlot, const I: u16, T>(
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
    fn open_blob<E: WorthEntity, F: BlobSlot, const I: u16, T>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
        max_bytes: u64,
        decode: impl FnOnce(&mut dyn std::io::Read) -> Result<T, Error>,
    ) -> Result<Option<T>, Error> {
        let opened = self.call.read(|| {
            self.observe_fields(id.id(), &[field.index()])?;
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
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::Exec(worth_exec::Error::WorkCeilingReached {
                    ceiling: max_bytes,
                }),
            ));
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
