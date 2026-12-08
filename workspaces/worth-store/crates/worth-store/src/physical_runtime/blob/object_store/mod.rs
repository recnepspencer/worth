pub(in crate::physical_runtime::blob) mod address;
pub(in crate::physical_runtime::blob) mod chunk_buffer;
mod error;
mod handle;
mod memory;
mod metadata;
#[cfg(test)]
mod tests;

pub use address::{BlobKey, BlobNamespace};
pub use error::BlobError;
pub use handle::{BlobReader, BlobStore, BlobWriteSession};
pub use memory::{MemoryBlobReader, MemoryBlobStore, MemoryBlobWriteSession};
pub use metadata::{
    BlobEtag, BlobHead, BlobListPage, BlobPutOptions, BlobReclaimReport, BlobWritePrecondition,
};
