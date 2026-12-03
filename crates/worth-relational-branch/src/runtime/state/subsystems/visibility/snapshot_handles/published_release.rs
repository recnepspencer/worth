//! Original-registration fact and its actual removed-binding retirement custody.
use super::super::SnapshotHandleBinding;
use super::published_registry::PublishedSnapshotHandleRegistry;
use crate::history::retention::RetentionBusy;
use crate::snapshots::data::{SnapshotHandle, SnapshotId, SnapshotReadPolicy};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, Weak,
};

#[derive(Clone, Copy, Debug)]
pub struct PublishedSnapshotRetirementInterrupted;

#[derive(Debug)]
pub struct PublishedSnapshotReleaseObservation {
    registry: Weak<PublishedSnapshotHandleRegistry>,
    snapshot_id: SnapshotId,
    branch_id: Arc<crate::history::data::BranchId>,
    version_id: crate::identity::data::VersionId,
    read_policy: SnapshotReadPolicy,
    released: AtomicBool,
    pub(super) retirement: Mutex<PublishedSnapshotRetirement>,
}
#[derive(Debug)]
pub(super) enum PublishedSnapshotRetirement {
    Registered,
    Removed(PublishedSnapshotBindingRetirement),
    Interrupted,
    Complete,
}
#[derive(Debug)]
pub(super) struct PublishedSnapshotBindingRetirement {
    binding: Option<SnapshotHandleBinding>,
    basis: Option<crate::history::retention::VisibilitySnapshotBasisRetirement>,
}
impl PublishedSnapshotRetirement {
    pub(super) fn removed(binding: SnapshotHandleBinding) -> Self {
        Self::Removed(PublishedSnapshotBindingRetirement {
            binding: Some(binding),
            basis: None,
        })
    }
}
impl PublishedSnapshotBindingRetirement {
    fn advance(&mut self) -> Result<bool, RetentionBusy> {
        if let Some(binding) = self.binding.take() {
            self.basis = Some(binding.basis.into_retirement());
            return Ok(false);
        }
        match self.basis.as_mut() {
            Some(basis) => basis.advance(),
            None => Ok(true),
        }
    }
}
impl PublishedSnapshotReleaseObservation {
    pub(super) fn new(
        registry: &Arc<PublishedSnapshotHandleRegistry>,
        snapshot_id: SnapshotId,
        binding: &SnapshotHandleBinding,
    ) -> Arc<Self> {
        Arc::new(Self {
            registry: Arc::downgrade(registry),
            snapshot_id,
            branch_id: binding.branch_id.clone(),
            version_id: binding.version_id,
            read_policy: binding.read_policy,
            released: AtomicBool::new(false),
            retirement: Mutex::new(PublishedSnapshotRetirement::Registered),
        })
    }
    pub(super) fn mark_released(&self) {
        self.released.store(true, Ordering::Release);
    }
    pub(super) fn snapshot_id(&self) -> SnapshotId {
        self.snapshot_id
    }
    pub(super) fn install_removed(&self, binding: SnapshotHandleBinding) {
        let mut phase = self
            .retirement
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *phase = PublishedSnapshotRetirement::removed(binding);
        self.mark_released();
    }
    /// Legacy synchronous release joins the SAME actual retirement phase.
    /// This method and final Drop deliberately retain their unbudgeted contract.
    pub fn finish_retirement_blocking(&self) -> bool {
        let mut phase = self
            .retirement
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if matches!(*phase, PublishedSnapshotRetirement::Removed(_)) {
            let retired = std::mem::replace(&mut *phase, PublishedSnapshotRetirement::Interrupted);
            drop(retired);
            *phase = PublishedSnapshotRetirement::Complete;
        }
        matches!(*phase, PublishedSnapshotRetirement::Complete)
    }
    pub fn retirement_complete(
        &self,
    ) -> Result<Option<bool>, PublishedSnapshotRetirementInterrupted> {
        let phase = match self.retirement.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return Ok(None),
        };
        if matches!(*phase, PublishedSnapshotRetirement::Interrupted) {
            return Err(PublishedSnapshotRetirementInterrupted);
        }
        Ok(Some(matches!(
            *phase,
            PublishedSnapshotRetirement::Complete
        )))
    }
    /// Called only under an authentic Native owner borrow, after exact removal.
    pub fn advance_retirement(
        &self,
    ) -> Result<Option<bool>, PublishedSnapshotRetirementInterrupted> {
        let mut phase = match self.retirement.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return Ok(None),
        };
        match &mut *phase {
            PublishedSnapshotRetirement::Registered => Err(PublishedSnapshotRetirementInterrupted),
            PublishedSnapshotRetirement::Interrupted => Err(PublishedSnapshotRetirementInterrupted),
            PublishedSnapshotRetirement::Complete => Ok(Some(true)),
            PublishedSnapshotRetirement::Removed(retirement) => match retirement.advance() {
                Err(_) => Ok(None),
                Ok(false) => Ok(Some(false)),
                Ok(true) => {
                    *phase = PublishedSnapshotRetirement::Complete;
                    Ok(Some(true))
                }
            },
        }
    }
    pub(super) fn belongs_to(&self, registry: &Arc<PublishedSnapshotHandleRegistry>) -> bool {
        Weak::ptr_eq(&self.registry, &Arc::downgrade(registry))
    }
    pub fn matches(&self, handle: &SnapshotHandle) -> bool {
        self.snapshot_id == handle.snapshot_id()
            && *self.branch_id == *handle.branch_id()
            && self.version_id == handle.version_id()
            && self.read_policy == handle.read_policy()
    }
    pub fn was_released(&self) -> bool {
        self.released.load(Ordering::Acquire)
    }
}
impl PartialEq for PublishedSnapshotReleaseObservation {
    fn eq(&self, other: &Self) -> bool {
        self.snapshot_id == other.snapshot_id && Weak::ptr_eq(&self.registry, &other.registry)
    }
}
impl Eq for PublishedSnapshotReleaseObservation {}

impl PublishedSnapshotReleaseObservation {
    pub(crate) fn while_removed_binding_locked<R>(&self, action: impl FnOnce() -> R) -> R {
        let locked = self.retirement.lock().unwrap();
        let answer = action();
        assert!(matches!(*locked, PublishedSnapshotRetirement::Removed(_)));
        answer
    }
}

/// Receiver-scoped fixtures for the Relational unit courts.
#[doc(hidden)]
pub trait PublishedSnapshotReleaseObservationFixturePort: Sized {
    fn while_removed_binding_locked_for_test<R>(&self, action: impl FnOnce() -> R) -> R;
}

impl PublishedSnapshotReleaseObservationFixturePort for PublishedSnapshotReleaseObservation {
    fn while_removed_binding_locked_for_test<R>(&self, action: impl FnOnce() -> R) -> R {
        self.while_removed_binding_locked(action)
    }
}
