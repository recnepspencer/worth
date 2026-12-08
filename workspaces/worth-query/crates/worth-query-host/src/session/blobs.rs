//! Governed streaming over the Home's reserved blob namespace.
//!
//! The world issues the staging handle after a completed upload.
//!
//! ```compile_fail,E0451
//! use worth_query_host::facade::blobs::{StagedBlob, StagedBlobId};
//! fn forge(id: StagedBlobId) -> StagedBlob {
//!     StagedBlob { id, digest: [0; 32], byte_len: 0 }
//! }
//! ```
//!
//! ```compile_fail,E0382
//! use worth_query_host::facade::blobs::StagedBlob;
//! fn reuse(staging: StagedBlob) {
//!     drop(staging);
//!     let _ = staging.id();
//! }
//! ```
//!
//! ```compile_fail,E0451
//! use worth_query_host::facade::blobs::BlobRef;
//! fn forge() -> BlobRef {
//!     BlobRef { object: [0; 32], digest: [0; 32], byte_len: 0 }
//! }
//! ```
//!
//! ```compile_fail,E0382
//! use worth_query_host::facade::blobs::BlobRef;
//! fn reuse(blob: BlobRef) {
//!     drop(blob);
//!     let _ = blob.digest();
//! }
//! ```

//! The typed attachment can initialize a candidate's column. The committed
//! reference is issued only once that candidate publishes.
//!
//! ```compile_fail,E0308
//! use worth_query_host::facade::blobs::{BlobRef, PendingBlobAttachment};
//! fn commit<Column>(pending: PendingBlobAttachment<Column>) -> BlobRef {
//!     pending
//! }
//! ```

use crate::application_home::branch_catalog::{authorize_blob_staging, blob_principal};
use crate::application_home::storage::{
    BlobKey, BlobNamespace, BlobPutOptions, BlobWritePrecondition,
};
use crate::program::InstallableProgram;
use worth_foundational::facade::HomeIncarnation;
use worth_runtime_world::facade::StagedBlobId;

use super::WorthQueryHostSession;

mod denial;
mod reader;
mod reclaim;
mod replay;
mod resumable;
mod staging;
pub use denial::BlobAccessDenial;
pub use reader::AuthorizedBlobReader;
pub use resumable::{ResumableStagePatch, ResumableUpload, ResumableUploadDenial};
pub use staging::StagedBlobWriter;

/// The relational blob capability of an authenticated session.
///
/// ```no_run
/// use worth_query_host::facade::blobs::{BlobAccessDenial, BlobPutOptions, StagedBlob};
/// use worth_query_host::{InstallableProgram, Session};
///
/// fn stage<P: InstallableProgram>(
///     session: &Session<'_, P>,
///     bytes: &mut impl std::io::Read,
/// ) -> Result<StagedBlob, BlobAccessDenial> {
///     let mut writer = session.blobs().begin_stage(BlobPutOptions::default())?;
///     writer.copy_from_reader(bytes)?;
///     writer.finish()
/// }
/// ```
pub struct SessionBlobs<'session, 'home, P: InstallableProgram> {
    session: &'session WorthQueryHostSession<'home, P::Schema, P>,
}

impl<'home, P: InstallableProgram> WorthQueryHostSession<'home, P::Schema, P> {
    pub fn blobs(&self) -> SessionBlobs<'_, 'home, P> {
        SessionBlobs { session: self }
    }
}

impl<'home, P: InstallableProgram> SessionBlobs<'_, 'home, P> {
    /// Abort an unattached staging owned by this authenticated principal.
    /// Cleanup remains available when the original request has been cancelled
    /// or the principal's staging ability has subsequently been revoked.
    pub fn abort_staged(&self, id: StagedBlobId) -> Result<(), BlobAccessDenial> {
        let home = self
            .session
            .home()
            .ok_or(BlobAccessDenial::StagedBlobUnavailable)?;
        let global = self
            .session
            .home
            .global()
            .ok_or(BlobAccessDenial::StagedBlobUnavailable)?;
        let deleting = global
            .world()
            .blob_staging()
            .abort_staged(id, blob_principal(self.session))?;
        remove_staging_entry(&home.relational_blob_store()?, &deleting)?;
        deleting.deleted();
        Ok(())
    }

    /// Checks the installed StageBlob ability and reserves staging space
    /// before it opens the Store upload.
    pub fn begin_stage(
        &self,
        mut options: BlobPutOptions,
    ) -> Result<StagedBlobWriter<'home>, BlobAccessDenial> {
        let principal =
            authorize_blob_staging(self.session).map_err(|_| BlobAccessDenial::StageDenied)?;
        let home = self
            .session
            .home()
            .ok_or(BlobAccessDenial::StagedBlobUnavailable)?;
        let global = self
            .session
            .home
            .global()
            .ok_or(BlobAccessDenial::StagedBlobUnavailable)?;
        let incarnation = home
            .home_incarnation()
            .unwrap_or_else(HomeIncarnation::initial);
        let store = home.relational_blob_store()?;
        let world = global.world().blob_staging();
        resumable::restore(world, &store)?;
        let staging = world.reserve(
            incarnation,
            principal,
            home.clock().sampler().monotonic(),
            home.relational_blob_staging_bytes(),
        )?;
        options
            .precondition
            .check(None)
            .map_err(super::super::application_home::storage::BlobError::from)?;
        options.precondition = BlobWritePrecondition::IfAbsent;
        let upload = store.begin_put(
            &staging_namespace(),
            &object_key(&staging.id().object_bytes()),
            options,
        )?;
        Ok(StagedBlobWriter::new(upload, staging, home.clock()))
    }
}

pub(crate) fn staging_namespace() -> BlobNamespace {
    BlobNamespace::parse("_worth.staged").expect("the reserved staging namespace is valid")
}

pub(crate) fn object_key(object: &[u8; 32]) -> BlobKey {
    use std::fmt::Write;

    let mut key = String::with_capacity(64);
    for byte in object {
        write!(&mut key, "{byte:02x}").expect("writing to a String is infallible");
    }
    BlobKey::parse(&key).expect("a hexadecimal object coordinate is a valid key")
}

pub(super) fn remove_staging_entry(
    store: &crate::application_home::storage::BlobStore<'_>,
    staging: &worth_runtime_world::facade::BlobStagingDeletion<'_>,
) -> Result<(), crate::application_home::storage::BlobError> {
    let id = staging.id();
    let key = if staging.attempt_owned() {
        crate::application_home::blob_authoring::lease_key(id)
    } else {
        object_key(&id.object_bytes())
    };
    store.delete(&staging_namespace(), &key)?;
    Ok(())
}
