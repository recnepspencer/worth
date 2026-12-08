use super::WorthQueryApplicationCommitReceipt;
use worth_runtime_world::facade::BlobRef;

impl WorthQueryApplicationCommitReceipt {
    /// Blob references that entered relational custody in this commit.
    pub fn attached_blobs(&self) -> &[BlobRef] {
        self.committed_product_publication.attached_blobs()
    }
}
