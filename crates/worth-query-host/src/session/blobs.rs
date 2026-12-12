//! Principal-bound staging and reads through disclosed blob fields.

use worth_query_decl::{BlobSlot, Declares, EntityRef, FieldRef, WorthEntity, WorthRow};
use worth_relational::{BlobUpload, StagedBlobId};
use worth_store::{BlobId, BlobReader};
use worth_value::Value;

use super::Session;
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// The session's blob plane.
pub struct SessionBlobs<'s, P> {
    session: &'s Session<P>,
}

impl<'s, P> SessionBlobs<'s, P> {
    pub(super) fn new(session: &'s Session<P>) -> Self {
        Self { session }
    }

    /// Starts an upload held by this session's principal for one day.
    pub fn writer(&self) -> Result<BlobUpload, Error> {
        let core = &self.session.core;
        core.admit(FrontDoorOp::Blobs)?;
        Ok(core.rel.begin_upload(self.session.principal())?)
    }

    /// Durable bytes available for resume. An attached writer must detach
    /// before this offset can be used to start another request.
    pub fn upload_offset(&self, id: StagedBlobId) -> Result<u64, Error> {
        let core = &self.session.core;
        core.admit(FrontDoorOp::Blobs)?;
        Ok(core.rel.upload_offset(self.session.principal(), id)?)
    }

    /// Continues from the durable prefix after a drop or restart.
    pub fn resume(&self, id: StagedBlobId) -> Result<BlobUpload, Error> {
        let core = &self.session.core;
        core.admit(FrontDoorOp::Blobs)?;
        Ok(core.rel.resume_upload(self.session.principal(), id)?)
    }

    /// Releases either an unfinished upload or a finished, unattached one.
    pub fn abort_staged(&self, id: StagedBlobId) -> Result<(), Error> {
        let core = &self.session.core;
        core.admit(FrontDoorOp::Blobs)?;
        Ok(core.rel.abort_upload(self.session.principal(), id)?)
    }

    /// Opens only the object named by the disclosed value. Keep the
    /// snapshot pinned until the reader has acquired its own hold.
    pub fn open<E: WorthEntity + WorthRow, F: BlobSlot, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<Option<BlobReader>, Error>
    where
        P: Declares<E>,
    {
        let pin = self.session.pin()?;
        let row = pin.disclosed(id)?.ok_or(Error::NotFound(id.id()))?;
        let Some(value) = row.field(field) else {
            return Ok(None);
        };
        let crate::DisclosedField::Value(value) = value else {
            return Err(Error::Withheld {
                field: field.name(),
            });
        };
        let Value::Blob(blob) = value else {
            return Err(crate::home::corrupt("blob field"));
        };
        let blobs = self.session.core.rel.store().blobs();
        Ok(Some(blobs.reader(BlobId::from_bytes(blob.chunk_root()))?))
    }
}
