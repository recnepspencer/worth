//! Product head movement participates in blob reclamation and installed projections.
use super::{
    HeadMoveAdmission, HeadMoveProvider, WorldHeadMove, WorldHeadMoveFate, WorldHeadMovePlan,
    WorldHeadMoveRefusal,
};
use crate::global_relational::{blobs::BlobHeadMoveHold, GlobalRelationalWorld};
use std::sync::{Arc, OnceLock, Weak};

#[derive(Debug, Default)]
pub(crate) struct HeadMoveProviders {
    projection: OnceLock<HeadMoveProvider>,
    blobs: OnceLock<Weak<GlobalRelationalWorld>>,
}

impl HeadMoveProviders {
    pub(crate) fn get(self: &Arc<Self>) -> Option<&Arc<Self>> {
        (self.projection.get().is_some() || self.blobs.get().is_some()).then_some(self)
    }

    pub(crate) fn set(&self, projection: HeadMoveProvider) -> bool {
        self.projection.set(projection).is_ok()
    }

    pub(crate) fn install_blobs(&self, world: Arc<GlobalRelationalWorld>) -> bool {
        self.blobs.set(Arc::downgrade(&world)).is_ok()
    }

    pub(super) fn admit(
        &self,
        movement: &WorldHeadMove,
    ) -> Result<HeadMoveAdmission, WorldHeadMoveRefusal> {
        let hold = self
            .blobs
            .get()
            .and_then(Weak::upgrade)
            .map(|world| world.hold_blob_head_move())
            .transpose()
            .map_err(|_| WorldHeadMoveRefusal {
                code: "blob_custody_unavailable".into(),
                detail: "Blob custody cannot admit this head movement.".to_owned(),
            })?
            .map(Arc::new);
        let mut plan = self
            .projection
            .get()
            .map(|provider| provider.admit(movement))
            .transpose()?;
        if let Some(hold) = &hold {
            plan = Some(Box::new(GuardedHeadMove {
                projection: plan,
                blob_hold: Arc::clone(hold),
            }));
        }
        Ok(HeadMoveAdmission {
            plan,
            _blob_hold: hold,
        })
    }
}

pub(crate) const BLOB_GUARD_ENTRY: &[u8] = b"worth.blob-guard.v1";

#[derive(Debug)]
struct GuardedHeadMove {
    projection: Option<Box<dyn WorldHeadMovePlan>>,
    blob_hold: Arc<BlobHeadMoveHold>,
}

impl WorldHeadMovePlan for GuardedHeadMove {
    fn entry(&self) -> Vec<u8> {
        self.projection
            .as_ref()
            .map_or_else(|| BLOB_GUARD_ENTRY.to_vec(), |plan| plan.entry())
    }

    fn settle(self: Box<Self>, fate: WorldHeadMoveFate) {
        self.blob_hold.finish(fate);
        if let Some(plan) = self.projection {
            plan.settle(fate);
        }
    }
}
