//! Exclude publication and snapshot admission while reclaiming committed objects.
use super::super::GlobalRelationalWorld;
use super::BlobStageDenial;
use crate::head_move::WorldHeadMoveFate;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum Hold {
    HeadMove,
    Snapshot,
    Collection,
}

struct HoldGuard {
    world: Arc<GlobalRelationalWorld>,
    hold: Hold,
}

pub struct BlobSnapshotHold {
    _hold: HoldGuard,
}

pub struct BlobCollection(HoldGuard);

pub(crate) struct BlobHeadMoveHold(HoldGuard);

impl std::fmt::Debug for BlobHeadMoveHold {
    fn fmt(&self, format: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        format
            .debug_struct("BlobHeadMoveHold")
            .finish_non_exhaustive()
    }
}

impl GlobalRelationalWorld {
    pub(crate) fn hold_blob_head_move(
        self: &Arc<Self>,
    ) -> Result<BlobHeadMoveHold, BlobStageDenial> {
        self.admit_blob_hold(Hold::HeadMove).map(BlobHeadMoveHold)
    }

    #[doc(hidden)]
    pub fn hold_blob_snapshot(self: &Arc<Self>) -> BlobSnapshotHold {
        let staging = self.blob_staging();
        let state = staging
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut state = staging
            .collection_released
            .wait_while(state, |state| state.collecting)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.snapshot_holds += 1;
        BlobSnapshotHold {
            _hold: HoldGuard {
                world: Arc::clone(self),
                hold: Hold::Snapshot,
            },
        }
    }

    #[doc(hidden)]
    pub fn begin_blob_collection(
        self: &Arc<Self>,
    ) -> Result<Option<BlobCollection>, BlobStageDenial> {
        let mut state = self.blob_staging().lock()?;
        if state.collecting || state.active_head_moves != 0 || state.snapshot_holds != 0 {
            return Ok(None);
        }
        state.collecting = true;
        Ok(Some(BlobCollection(HoldGuard {
            world: Arc::clone(self),
            hold: Hold::Collection,
        })))
    }

    fn admit_blob_hold(self: &Arc<Self>, hold: Hold) -> Result<HoldGuard, BlobStageDenial> {
        let mut state = self.blob_staging().lock()?;
        if state.collecting {
            return Err(BlobStageDenial::Unavailable);
        }
        match hold {
            Hold::HeadMove => state.active_head_moves += 1,
            Hold::Snapshot => state.snapshot_holds += 1,
            Hold::Collection => unreachable!("collection requires an idle owner"),
        }
        Ok(HoldGuard {
            world: Arc::clone(self),
            hold,
        })
    }
}

impl BlobCollection {
    #[doc(hidden)]
    pub fn resume_after(&self) -> Option<[u8; 32]> {
        self.0
            .world
            .blob_staging()
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .committed_cursor
    }

    /// Deletes cataloged objects outside the admitted live branch cut and
    /// staging table. This also handles leases from a previous boot, whose
    /// monotonic deadline can no longer admit attachment.
    #[doc(hidden)]
    pub fn retire_unreferenced<E>(
        &self,
        live: &std::collections::BTreeMap<[u8; 32], usize>,
        examined: impl IntoIterator<Item = [u8; 32]>,
        next: Option<[u8; 32]>,
        mut retire: impl FnMut([u8; 32]) -> Result<(), E>,
    ) -> Result<(), E> {
        let staging = self.0.world.blob_staging();
        for object in examined {
            if live.contains_key(&object) {
                continue;
            }
            let staged = staging
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .leases
                .values()
                .any(|lease| lease.object == object);
            if !staged {
                retire(object)?;
                staging
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .committed
                    .remove(&object);
            }
        }
        staging
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .committed_cursor = next;
        Ok(())
    }
}

impl BlobHeadMoveHold {
    pub(crate) fn finish(&self, fate: WorldHeadMoveFate) {
        if fate == WorldHeadMoveFate::Unresolved {
            self.0
                .world
                .blob_staging()
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .unresolved = true;
        }
    }
}

impl Drop for HoldGuard {
    fn drop(&mut self) {
        let mut state = self
            .world
            .blob_staging()
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match self.hold {
            Hold::HeadMove => state.active_head_moves -= 1,
            Hold::Snapshot => state.snapshot_holds -= 1,
            Hold::Collection => {
                state.collecting = false;
                self.world.blob_staging().collection_released.notify_all();
            }
        }
    }
}
