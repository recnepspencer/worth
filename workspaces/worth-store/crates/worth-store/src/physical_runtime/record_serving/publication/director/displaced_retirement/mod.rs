pub(super) mod arena_retirement;
pub(super) mod blob_reclaim;
pub(super) mod blob_reclaim_released;
pub(super) mod release_head_preparation;
pub(super) mod released_control_placement;
pub(super) mod retirement;
pub(super) mod retirement_progression;
pub(super) mod retirement_release;

#[cfg(feature = "certification-test-authority")]
use super::AtomicU8;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Default)]
pub(super) struct DisplacedRetirementQueue {
    claimed: Arc<AtomicBool>,
    retirement_release: Mutex<Option<retirement_release::PendingRetirementRelease>>,
    #[cfg(feature = "certification-test-authority")]
    pub(super) retirement_intent_gate: retirement::RetirementIntentGate,
    #[cfg(feature = "certification-test-authority")]
    pub(super) retirement_kill_seam: AtomicU8,
    #[cfg(feature = "certification-test-authority")]
    pub(super) retirement_kill_arrived: std::sync::Arc<AtomicBool>,
    #[cfg(feature = "certification-test-authority")]
    pub(super) stop_before_retirement_delete: AtomicBool,
    #[cfg(feature = "certification-test-authority")]
    pub(super) stop_after_retirement_delete: AtomicBool,
}

impl DisplacedRetirementQueue {
    fn lock_pending_release(
        &self,
    ) -> MutexGuard<'_, Option<retirement_release::PendingRetirementRelease>> {
        self.retirement_release
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Maintenance can retry a redundant pass after the current claim drops.
    pub(super) fn claim(&self) -> Option<RetirementLaneClaim<'_>> {
        self.claim_latch()?;
        Some(RetirementLaneClaim(&self.claimed))
    }

    #[cfg(feature = "certification-test-authority")]
    pub(super) fn claim_owned(&self) -> Option<OwnedRetirementLaneClaim> {
        self.claim_latch()?;
        Some(OwnedRetirementLaneClaim(Arc::clone(&self.claimed)))
    }

    fn claim_latch(&self) -> Option<()> {
        self.claimed
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(drop)
    }
}

#[must_use = "the retirement lane is released when the claim is dropped"]
pub(in crate::physical_runtime) struct RetirementLaneClaim<'lane>(&'lane AtomicBool);

impl Drop for RetirementLaneClaim<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[cfg(feature = "certification-test-authority")]
pub(in crate::physical_runtime) struct OwnedRetirementLaneClaim(Arc<AtomicBool>);

#[cfg(feature = "certification-test-authority")]
impl Drop for OwnedRetirementLaneClaim {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::DisplacedRetirementQueue;

    #[test]
    fn one_pass_holds_the_lane_until_its_claim_drops() {
        let queue = DisplacedRetirementQueue::default();
        let first = queue.claim().expect("an idle lane is claimable");
        assert!(queue.claim().is_none());
        drop(first);
        assert!(queue.claim().is_some());
    }

    #[test]
    fn an_unwinding_pass_releases_the_lane() {
        let queue = DisplacedRetirementQueue::default();
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _claim = queue.claim().expect("an idle lane is claimable");
            panic!("retirement pass failed");
        }));
        assert!(unwound.is_err());
        assert!(queue.claim().is_some());
    }

    #[cfg(feature = "certification-test-authority")]
    #[test]
    fn an_owned_claim_blocks_borrowed_passes_until_drop() {
        let queue = DisplacedRetirementQueue::default();
        let borrowed = queue.claim().unwrap();
        assert!(queue.claim_owned().is_none());
        drop(borrowed);

        let owned = queue.claim_owned().unwrap();
        assert!(queue.claim().is_none());
        drop(owned);
        assert!(queue.claim().is_some());
    }
}
