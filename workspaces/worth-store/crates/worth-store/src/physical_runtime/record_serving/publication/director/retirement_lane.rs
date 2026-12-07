//! The single claimant of one runtime's retirement lane.
//!
//! Retirement passes over the displaced-artifact queue are redundant with one
//! another: whichever pass holds the lane retires the head the other would
//! have. A pass that finds the lane claimed therefore reports `Waiting` to its
//! scheduled maintenance, which runs it again, instead of queueing behind
//! media work it would only repeat. The claim is an ownership fact, not a
//! lock on media, so it neither waits nor nests inside an executor permit.
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Default)]
pub(super) struct RetirementLane {
    claimed: AtomicBool,
}

/// The lane's claim, released when dropped, including during unwinding.
#[must_use = "the retirement lane is released when the claim is dropped"]
pub(in crate::physical_runtime) struct RetirementLaneClaim<'lane> {
    lane: &'lane RetirementLane,
}

impl RetirementLane {
    /// Claims the lane, or `None` while another pass holds it.
    pub(super) fn claim(&self) -> Option<RetirementLaneClaim<'_>> {
        self.claimed
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| RetirementLaneClaim { lane: self })
    }
}

impl Drop for RetirementLaneClaim<'_> {
    fn drop(&mut self) {
        self.lane.claimed.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::RetirementLane;

    #[test]
    fn one_pass_holds_the_lane_until_its_claim_drops() {
        let lane = RetirementLane::default();
        let first = lane.claim().expect("an idle lane is claimable");
        assert!(lane.claim().is_none());
        drop(first);
        assert!(lane.claim().is_some());
    }

    #[test]
    fn an_unwinding_pass_releases_the_lane() {
        let lane = RetirementLane::default();
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _claim = lane.claim().expect("an idle lane is claimable");
            panic!("retirement pass failed");
        }));
        assert!(unwound.is_err());
        assert!(lane.claim().is_some());
    }
}
