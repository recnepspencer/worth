//! Principal-bound staging and reads through disclosed blob fields.

use worth_query_decl::lowering::{
    Action, BlobSlot, Declares, Entity, FieldRef, Latest, ProgramScope, WorthAction, WorthEntity,
    WorthRow, WritableField, WritesField,
};
use worth_query_decl::{EntityRef, WorthEmptyAction};
use worth_relational::StagedBlobId;
use worth_store::{BlobId, BlobReader};
use worth_value::Value;

use super::Session;
use crate::{write::Repeat, Error, SnapshotRead};

/// A principal-bound resumable blob upload.
pub struct BlobUpload(worth_home::BlobUpload);

impl BlobUpload {
    /// Durable bytes already committed to the upload stream.
    pub fn durable_len(&self) -> u64 {
        self.0.durable_len()
    }

    /// The custody ticket identifying this upload.
    pub fn lease(&self) -> StagedBlobId {
        self.0.lease()
    }

    /// Append bytes to the upload stream.
    pub fn push(&mut self, bytes: &[u8]) -> Result<(), Error> {
        Ok(self.0.push(bytes)?)
    }

    /// Flush buffered bytes durably without completing the upload.
    pub fn flush(&mut self) -> Result<(), Error> {
        Ok(self.0.flush()?)
    }

    /// Verify staged chunks ahead of committing.
    pub fn prepare_commit(&mut self) -> Result<bool, Error> {
        Ok(self.0.prepare_commit()?)
    }

    /// Finalize the upload into a staged custody ticket ready for attachment.
    pub fn commit(self) -> Result<StagedBlobId, Error> {
        Ok(self.0.commit()?)
    }

    /// Abort an in-progress upload and release its custody.
    pub fn abort(self) -> Result<(), Error> {
        Ok(self.0.abort()?)
    }

    /// Durable bytes available for resume of staged upload `id`.
    pub fn offset<P: ProgramScope>(session: &Session<P>, id: StagedBlobId) -> Result<u64, Error> {
        let core = &session.inner.core;
        core.require_open()?;
        Ok(core.rel.upload_offset(session.principal(), id)?)
    }

    /// Continue from the durable prefix of staged upload `id`.
    pub fn resume<P: ProgramScope>(session: &Session<P>, id: StagedBlobId) -> Result<Self, Error> {
        let core = &session.inner.core;
        session.admit_staging()?;
        Ok(Self(core.rel.resume_upload(session.principal(), id)?))
    }

    /// Release either an unfinished upload or a finished, unattached one.
    pub fn abort_staged<P: ProgramScope>(
        session: &Session<P>,
        id: StagedBlobId,
    ) -> Result<(), Error> {
        let core = &session.inner.core;
        session.admit_staging()?;
        Ok(core.rel.abort_upload(session.principal(), id)?)
    }
}

impl<P: ProgramScope> Session<P> {
    // Uploads are principal-owned storage. An inert branch may edit
    // its own attachments without gaining authority to dispatch effects.
    fn admit_staging(&self) -> Result<(), Error> {
        let core = &self.inner.core;
        core.require_open()?;
        core.rel.branch(self.branch()?)?;
        Ok(())
    }

    /// Starts an upload held by this session's principal for one day.
    pub fn upload_blob(&self) -> Result<BlobUpload, Error> {
        let core = &self.inner.core;
        self.admit_staging()?;
        Ok(BlobUpload(core.rel.begin_upload(self.principal())?))
    }

    /// Attaches a committed staged blob upload to declared blob `field` of `id`
    /// under zero-field action `A`, without exposing a `Draft` closure.
    pub fn attach_blob<A, E, F, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
        staged: StagedBlobId,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E> + Declares<Action, A>,
        A: WorthAction<Basis = Latest> + WorthEmptyAction + WritesField<E, I>,
        E: WorthEntity + WritableField<I, A>,
        F: BlobSlot,
    {
        let branch = self.branch()?;
        let resources = self.resources_ref()?;
        crate::write::act::<P, A, (), ((), Option<worth_home::Receipt>), Error>(
            &self.inner.core,
            resources,
            (branch, self.inner.actor),
            (id.id(), None, None),
            None,
            worth_query_runtime::plan_intent(
                self.program().name(),
                A::ACTION,
                id.id(),
                &[],
                None,
                None,
            ),
            Repeat::Fresh,
            None,
            &mut |draft| draft.attach_blob(id, field, staged),
            None,
        )
        .map(|(made, _)| made)
    }

    /// Opens the attachment at a fresh session head. For a row selected
    /// earlier, use [`crate::SnapshotRead::open_blob`] on the selecting snapshot.
    pub fn open_blob<E: WorthEntity + WorthRow, F: BlobSlot, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<Option<BlobReader>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.pin()?.open_blob(id, field)
    }
}

impl crate::read::PinnedCore {
    pub(crate) fn open_blob<E: WorthEntity + WorthRow, F: BlobSlot, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<Option<BlobReader>, Error> {
        let pinned = self.pinned()?;
        pinned.core.require_open()?;
        self.with_row(id, |row| {
            let row = row.ok_or(Error::not_found_entity(id.id()))?;
            let Some(value) = row.field(field) else {
                return Ok(None);
            };
            let worth_query_decl::lowering::DisclosedField::Value(value) = value else {
                return Err(worth_query_runtime::error_from_inner(
                    worth_query_runtime::ErrorInner::Withheld {
                        field: field.name(),
                    },
                ));
            };
            let Value::Blob(blob) = value else {
                return Err(crate::home::corrupt("blob field"));
            };
            let blob = BlobId::from_bytes(blob.chunk_root());
            Ok(Some(pinned.blobs().reader(blob)?))
        })
    }
}
