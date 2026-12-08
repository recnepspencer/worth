use super::WorthQueryPrimaryGraphApplicationAttempt;
use worth_runtime_world::facade::BlobPromotion;

impl WorthQueryPrimaryGraphApplicationAttempt {
    pub(crate) fn has_blob_promotion(&self) -> bool {
        self.effects.blob_promotion.is_some()
    }

    pub(crate) fn take_blob_promotion(&mut self) -> Option<BlobPromotion> {
        self.effects.blob_promotion.take()
    }
}
