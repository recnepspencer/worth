//! The mandatory head-move journal entry can carry blob custody beside reachability.
use super::{HeadMoveAdmission, WorldHeadMoveFate, WorldHeadMovePlan};
use crate::global_relational::blobs::BlobPromotion;
use crate::identity::CompositeCommitIdentity;

pub(crate) const ENTRY_TAG: &[u8] = b"worth.blob-custody.v1\0";

#[derive(Debug)]
struct BlobHeadMove {
    head: CompositeCommitIdentity,
    reachability: Option<Box<dyn WorldHeadMovePlan>>,
    promotion: BlobPromotion,
}

impl HeadMoveAdmission {
    pub(crate) fn join_blob_promotion(
        &mut self,
        head: CompositeCommitIdentity,
        promotion: BlobPromotion,
    ) {
        self.plan = Some(Box::new(BlobHeadMove {
            head,
            reachability: self.plan.take(),
            promotion,
        }));
    }
}

impl WorldHeadMovePlan for BlobHeadMove {
    fn entry(&self) -> Vec<u8> {
        let prior = self.reachability.as_ref().map(|plan| plan.entry());
        let mut entry = ENTRY_TAG.to_vec();
        entry.extend(self.head.ordinal().to_le_bytes());
        let reachability = prior.as_deref().unwrap_or_default();
        entry.extend((reachability.len() as u64).to_le_bytes());
        entry.extend(reachability);
        self.promotion.entry(&mut entry);
        entry
    }

    fn settle(self: Box<Self>, fate: WorldHeadMoveFate) {
        self.promotion.settle(self.head.ordinal(), fate);
        if let Some(reachability) = self.reachability {
            reachability.settle(fate);
        }
    }
}
