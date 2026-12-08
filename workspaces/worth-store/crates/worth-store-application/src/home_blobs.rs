use std::sync::{Arc, Weak};

use worth_store::physical_runtime::{BlobError, BlobStore, ServingPhysicalRuntime};

use crate::WorldReadmittedApplicationHome;

/// A Home-owned blob endpoint that does not extend the Home's lifetime.
pub struct HomeBlobStoreSource(Weak<ServingPhysicalRuntime>);

impl HomeBlobStoreSource {
    /// Borrows the blob store during a single caller operation, if the Home
    /// still owns its serving Store.
    pub fn with_blobs<T>(
        &self,
        operation: impl FnOnce(BlobStore<'_>) -> T,
    ) -> Option<Result<T, BlobError>> {
        let serving = self.0.upgrade()?;
        Some(
            directory_blobs(&serving)
                .map(BlobStore::for_query_outputs)
                .map(operation),
        )
    }
}

impl<D, I, E, Ctx, T> WorldReadmittedApplicationHome<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    E: Send + Sync + 'static,
    Ctx: Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// The named blob capability of this Directory Home.
    pub fn blobs(&self) -> Result<BlobStore<'_>, BlobError> {
        self.storage().named_blobs().map(BlobStore::for_application)
    }

    /// Lends the Home's reserved staging endpoint to its governing runtime.
    /// The streaming handles it issues borrow the Home directly.
    #[doc(hidden)]
    pub fn relational_blob_store(&self) -> Result<BlobStore<'_>, BlobError> {
        self.storage().named_blobs()?.for_relational_staging()
    }

    #[doc(hidden)]
    pub fn blob_store_source(&self) -> HomeBlobStoreSource {
        self.storage().blob_store_source()
    }
}

impl<'home> crate::ApplicationHomeStorage<'home> {
    pub(crate) fn named_blobs(&self) -> Result<BlobStore<'home>, BlobError> {
        directory_blobs(&self.context.serving)
    }

    fn blob_store_source(&self) -> HomeBlobStoreSource {
        HomeBlobStoreSource(Arc::downgrade(&self.context.serving))
    }
}

fn directory_blobs(runtime: &ServingPhysicalRuntime) -> Result<BlobStore<'_>, BlobError> {
    runtime
        .blob_store(crate::open::physical_admission::placement())
        .map(BlobStore::directory)
}
