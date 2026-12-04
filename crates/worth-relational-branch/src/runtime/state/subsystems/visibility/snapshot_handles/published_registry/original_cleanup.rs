//! Exact original-cell removal, retaining actual custody before unlocking.
use super::super::published_release::PublishedSnapshotRetirement;
use super::super::PublishedSnapshotCapacityOwner;
use super::*;

#[derive(Clone, Copy, Debug)]
pub struct PublishedSnapshotRegistrationMismatch;

impl PublishedSnapshotHandleRegistry {
    pub fn try_remove_original(
        &self,
        original: &PublishedSnapshotReleaseObservation,
        capacity: &PublishedSnapshotCapacityOwner,
    ) -> Result<Option<bool>, PublishedSnapshotRegistrationMismatch> {
        use std::sync::TryLockError;
        let mut entries = match self.entries.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(error)) => error.into_inner(),
            Err(TryLockError::WouldBlock) => return Ok(None),
        };
        let mut phase = match original.retirement.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(error)) => error.into_inner(),
            Err(TryLockError::WouldBlock) => return Ok(None),
        };
        let snapshot_id = original.snapshot_id();
        match entries.by_id.get(&snapshot_id) {
            Some(entry) if !std::ptr::eq(entry.release.as_ref(), original) => {
                return Err(PublishedSnapshotRegistrationMismatch)
            }
            None if !matches!(*phase, PublishedSnapshotRetirement::Registered) => {
                return Ok(Some(false))
            }
            None => return Err(PublishedSnapshotRegistrationMismatch),
            Some(_) => {}
        }
        if !matches!(*phase, PublishedSnapshotRetirement::Registered) {
            return Err(PublishedSnapshotRegistrationMismatch);
        }
        let registration = entries.remove(snapshot_id).expect(/* Proof: The exact entry and original release cell were checked under this same registry mutex immediately above. */ "checked published registration remains present");
        *phase = PublishedSnapshotRetirement::removed(registration.binding);
        original.mark_released();
        capacity.release();
        Ok(Some(true))
    }
}

impl PublishedSnapshotHandleRegistry {
    pub(in crate::internal_port::runtime::state::subsystems::visibility::snapshot_handles) fn while_locked<
        R,
    >(
        &self,
        expected: usize,
        action: impl FnOnce() -> R,
    ) -> R {
        let locked = self.entries.lock().unwrap();
        let answer = action();
        assert_eq!(locked.by_id.len(), expected);
        answer
    }
}
