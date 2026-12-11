//! Blob uploads and reads. An upload streams into a staged lease held in
//! the uploader's custody, so a crashed or abandoned upload is resumed or
//! aborted only by the principal that started it. A committed upload
//! answers the [`BlobRef`] a row stores, its content digest taken from the
//! bytes the store persisted; a blob is read back only through a field
//! its reader observes.

use std::sync::Arc;

use worth_id::EntityId;
use worth_query_decl::{
    BlobField, Declares, EntityRef, FieldRef, FieldType, WorthEntity, WorthRow,
};
use worth_store::{BlobId, BlobReader, BlobWriter, LeaseId};
use worth_value::{BlobRef, Value, WorthBinaryValue};

use super::Session;
use crate::home::{corrupt, Core, HostRecord};
use crate::lifecycle::FrontDoorOp;

use crate::Error;

/// Which principal holds each staging lease.
/// The principal holding a staging lease.
struct Custody {
    lease: u64,
    holder: EntityId,
}

impl HostRecord for Custody {
    const SPACE: &'static str = "worth.host.blob-lease";
    const INDEXED: bool = false;

    fn key(&self) -> Vec<u8> {
        self.lease.to_le_bytes().to_vec()
    }

    fn fields(&self) -> Vec<Value> {
        vec![Value::Entity(self.holder)]
    }

    fn decode(key: &[u8], fields: &[Value]) -> Result<Self, Error> {
        match (key.try_into(), fields) {
            (Ok(lease), [Value::Entity(holder)]) => Ok(Self {
                lease: u64::from_le_bytes(lease),
                holder: *holder,
            }),
            _ => Err(corrupt("blob custody record")),
        }
    }
}

/// A declared blob field type.
// v2-guard: law-trait
pub trait BlobSlot: FieldType {
    /// The blob the field references, when it holds one.
    fn blob_ref(&self) -> Option<&BlobRef>;
}

impl<T: FieldType + WorthBinaryValue> BlobSlot for BlobField<T> {
    fn blob_ref(&self) -> Option<&BlobRef> {
        Some(self.blob())
    }
}

impl<T: FieldType + WorthBinaryValue> BlobSlot for Option<BlobField<T>> {
    fn blob_ref(&self) -> Option<&BlobRef> {
        self.as_ref().map(BlobField::blob)
    }
}

/// The session's blob plane.
pub struct SessionBlobs<'s, P> {
    session: &'s Session<P>,
}

/// One upload in progress.
pub struct BlobUpload {
    writer: BlobWriter,
    core: Arc<Core>,
}

impl<'s, P> SessionBlobs<'s, P> {
    pub(super) fn new(session: &'s Session<P>) -> Self {
        Self { session }
    }

    /// Starts an upload under a fresh staging lease held by this session's
    /// principal.
    pub fn writer(&self) -> Result<BlobUpload, Error> {
        let core = &self.session.core;
        core.admit(FrontDoorOp::Blobs)?;
        let writer = core.rel.stage_blob()?;
        let custody = Custody {
            lease: writer.lease().get(),
            holder: self.session.principal(),
        };
        if let Err(refused) = core.records().edit(|records| records.put(&custody)) {
            writer.abort()?;
            return Err(refused);
        }
        Ok(BlobUpload {
            writer,
            core: core.clone(),
        })
    }

    /// Resumes this principal's staged upload of `lease` after a restart.
    /// Only its durable prefix survived, [`BlobUpload::len`] bytes; push
    /// the rest from there. A lease another principal holds refuses as one
    /// that does not exist.
    pub fn resume(&self, lease: LeaseId) -> Result<BlobUpload, Error> {
        let core = &self.session.core;
        held(core, lease, self.session.principal())?;
        let writer = core.rel.store().blobs().resume(lease)?;
        Ok(BlobUpload {
            writer,
            core: core.clone(),
        })
    }

    /// Aborts this principal's staged upload of `lease`, releasing its
    /// chunks.
    pub fn abort_staged(&self, lease: LeaseId) -> Result<(), Error> {
        let core = &self.session.core;
        held(core, lease, self.session.principal())?;
        core.rel.store().blobs().abort_staged(lease)?;
        release(core, lease)
    }

    /// Reads the blob `field` of `id` references (`Read + Seek`): `None`
    /// when the field holds none; a row the reader may not see refuses as
    /// absent and a field it may not observe as withheld.
    pub fn open<E: WorthEntity + WorthRow, F: BlobSlot, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<Option<BlobReader>, Error>
    where
        P: Declares<E>,
    {
        let row = self.session.pin()?.disclosed(id)?;
        let Some(value) = row.field(field) else {
            return Ok(None);
        };
        let crate::DisclosedField::Value(value) = value else {
            return Err(Error::Withheld {
                field: field.name(),
            });
        };
        let Some(blob) = F::from_value(value)?.blob_ref().copied() else {
            return Ok(None);
        };
        let blobs = self.session.core.rel.store().blobs();
        Ok(Some(blobs.reader(BlobId::from_bytes(blob.chunk_root()))?))
    }
}

/// Refuses unless `principal` holds `lease`.
fn held(core: &Core, lease: LeaseId, principal: EntityId) -> Result<(), Error> {
    core.admit(FrontDoorOp::Blobs)?;
    let custody = core.records().get::<Custody>(&lease.get().to_le_bytes())?;
    match custody {
        Some(custody) if custody.holder == principal => Ok(()),
        Some(_) | None => Err(worth_store::Error::LeaseMissing { lease: lease.get() }.into()),
    }
}

fn release(core: &Core, lease: LeaseId) -> Result<(), Error> {
    let key = lease.get().to_le_bytes();
    core.records()
        .edit(|records| records.remove::<Custody>(&key))
}

impl BlobUpload {
    /// The staging lease that resumes or aborts this upload.
    pub fn lease(&self) -> LeaseId {
        self.writer.lease()
    }

    /// Bytes pushed so far.
    pub fn len(&self) -> u64 {
        self.writer.len()
    }

    pub fn is_empty(&self) -> bool {
        self.writer.is_empty()
    }

    pub fn push(&mut self, bytes: &[u8]) -> Result<(), Error> {
        Ok(self.writer.push(bytes)?)
    }

    /// Seals the upload: the reference a row stores. Its content digest
    /// is the store's own over the persisted bytes.
    pub fn commit(self) -> Result<BlobRef, Error> {
        let lease = self.writer.lease();
        let length = self.writer.len();
        let id = self.writer.commit()?;
        release(&self.core, lease)?;
        Ok(BlobRef::new(id.to_bytes(), id.to_bytes(), length))
    }

    /// Abandons the upload and releases its chunks.
    pub fn abort(self) -> Result<(), Error> {
        let lease = self.writer.lease();
        self.writer.abort()?;
        release(&self.core, lease)
    }
}
