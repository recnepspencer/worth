use super::{PublicationCustody, WorthQueryCommittedProductPublication};
use std::sync::Arc;
use worth_runtime_world::facade::BlobRef;

impl WorthQueryCommittedProductPublication {
    pub(crate) fn attached_blobs(&self) -> &Arc<[BlobRef]> {
        match &self.custody {
            PublicationCustody::Performed(receipt) => receipt.attached_blobs(),
            PublicationCustody::Described(description)
            | PublicationCustody::CoCommitted { description, .. }
            | PublicationCustody::SettledMovement { description, .. } => {
                &description.blob_references
            }
        }
    }
}
