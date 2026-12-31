//! Principal-bound staging and reads through disclosed blob fields.

use worth_authz::DisclosedOptional;
use worth_home::BlobUpload;
use worth_query_decl::{
    lowering::BlobSlot, Declares, Entity, EntityRef, FieldRef, WorthEntity, WorthRow,
};
use worth_relational::StagedBlobId;
use worth_store::{BlobId, BlobReader};
use worth_value::Value;

use super::Session;
use crate::{Error, PinnedSnapshot};

impl<P: worth_query_decl::WorthProgram> crate::Home<P> {
    /// Trusted driver read. The ledger supplies both the source slot and
    /// the pinned object. The current field never substitutes its new bytes.
    #[inline]
    pub fn open_effect_input(
        &self,
        effect: u64,
        index: usize,
        agent: worth_query_decl::EntityId,
        purpose: worth_query_decl::PurposeId,
    ) -> Result<BlobReader, Error> {
        self.core.open_effect_input(effect, index, agent, purpose)
    }
}

impl crate::home::Core {
    fn open_effect_input(
        self: &std::sync::Arc<Self>,
        effect: u64,
        index: usize,
        agent: worth_query_decl::EntityId,
        purpose: worth_query_decl::PurposeId,
    ) -> Result<BlobReader, Error> {
        self.require_open()?;
        let record = self.rel.effect(effect)?;
        let input = record.retained_input(index).ok_or(Error::LeaseChanged)?;
        let mut session = self.session(agent)?;
        session.set_purpose(Some(purpose));
        let snapshot = crate::read::PinnedCore::head(self, record.origin(), session.reader())?;
        let pinned = snapshot.pinned()?;
        let (entity, aspect) = input.source();
        pinned.read(|view| {
            let (_, fields) = view.fields(entity, &[aspect])?.ok_or(Error::LeaseChanged)?;
            // Current disclosure grants access. The ledger supplies the bytes.
            let [DisclosedOptional::Present(_) | DisclosedOptional::Absent] = fields.as_slice()
            else {
                return Err(Error::LeaseChanged);
            };
            let blob = input.blob();
            let reader = pinned
                .blobs()
                .reader(BlobId::from_bytes(blob.chunk_root()))?;
            if reader.content_digest() != blob.content_digest() || reader.len() != blob.length() {
                return Err(crate::home::corrupt("effect input"));
            }
            Ok(reader)
        })
    }
}

/// The session's blob plane.
pub struct SessionBlobs<'s, P> {
    session: &'s Session<P>,
}

impl<'s, P> SessionBlobs<'s, P> {
    pub(super) fn new(session: &'s Session<P>) -> Self {
        Self { session }
    }

    // Uploads are principal-owned storage. An inert branch may edit
    // its own attachments without gaining authority to dispatch effects.
    fn admit_staging(&self) -> Result<(), Error> {
        let core = &self.session.inner.core;
        core.require_open()?;
        core.rel.branch(self.session.branch()?)?;
        Ok(())
    }

    /// Starts an upload held by this session's principal for one day.
    pub fn writer(&self) -> Result<BlobUpload, Error> {
        let core = &self.session.inner.core;
        self.admit_staging()?;
        Ok(core.rel.begin_upload(self.session.principal())?)
    }

    /// Durable bytes available for resume. An attached writer must detach
    /// before this offset can be used to start another request.
    pub fn upload_offset(&self, id: StagedBlobId) -> Result<u64, Error> {
        let core = &self.session.inner.core;
        core.require_open()?;
        Ok(core.rel.upload_offset(self.session.principal(), id)?)
    }

    /// Continues from the durable prefix after a drop or restart.
    pub fn resume(&self, id: StagedBlobId) -> Result<BlobUpload, Error> {
        let core = &self.session.inner.core;
        self.admit_staging()?;
        Ok(core.rel.resume_upload(self.session.principal(), id)?)
    }

    /// Releases either an unfinished upload or a finished, unattached one.
    pub fn abort_staged(&self, id: StagedBlobId) -> Result<(), Error> {
        let core = &self.session.inner.core;
        self.admit_staging()?;
        Ok(core.rel.abort_upload(self.session.principal(), id)?)
    }

    /// Opens the attachment at a fresh session head. For a row selected
    /// earlier, use [`PinnedSnapshot::open_blob`] on the selecting snapshot.
    pub fn open<E: WorthEntity + WorthRow, F: BlobSlot, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<Option<BlobReader>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.session.pin()?.open_blob(id, field)
    }
}

impl<P> PinnedSnapshot<P> {
    /// Opens this commit's attachment under the reader's current authority.
    /// An empty slot returns `None`, a hidden or missing row [`Error::NotFound`],
    /// and a withheld field [`Error::Withheld`]. The reader acquires its own
    /// hold before the snapshot can be released.
    #[inline]
    pub fn open_blob<E: WorthEntity + WorthRow, F: BlobSlot, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<Option<BlobReader>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.open_blob::<E, F, I>(id, field)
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
            let row = row.ok_or(Error::NotFound(id.id()))?;
            let Some(value) = row.field(field) else {
                return Ok(None);
            };
            let worth_query_decl::lowering::DisclosedField::Value(value) = value else {
                return Err(Error::Withheld {
                    field: field.name(),
                });
            };
            let Value::Blob(blob) = value else {
                return Err(crate::home::corrupt("blob field"));
            };
            let blob = BlobId::from_bytes(blob.chunk_root());
            Ok(Some(pinned.blobs().reader(blob)?))
        })
    }
}
