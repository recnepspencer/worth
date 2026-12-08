use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::FrameCacheDenial;

const FRAME_UNIT: u64 = 1 << 32;

/// One Store-wide admission for both dimensions. Owners update their local
/// pin state under the shard or staging lock; this budget takes neither lock.
#[derive(Debug)]
pub(super) struct PinBudget {
    counts: AtomicU64,
    pinned_frames: u32,
    pin_leases: u32,
}

impl PinBudget {
    pub(super) const fn new(pinned_frames: u32, pin_leases: u32) -> Self {
        Self {
            counts: AtomicU64::new(0),
            pinned_frames,
            pin_leases,
        }
    }

    pub(super) fn check(&self, new_frame: bool) -> Result<(), FrameCacheDenial> {
        self.check_counts(self.counts.load(Relaxed), new_frame)
    }

    pub(super) fn acquire(&self, new_frame: bool) -> Result<(), FrameCacheDenial> {
        let increment = u64::from(new_frame) * FRAME_UNIT + 1;
        let mut current = self.counts.load(Relaxed);
        loop {
            self.check_counts(current, new_frame)?;
            match self
                .counts
                .compare_exchange_weak(current, current + increment, Relaxed, Relaxed)
            {
                Ok(_) => return Ok(()),
                Err(observed) => current = observed,
            }
        }
    }

    pub(super) fn release(&self, frames: u32, leases: u32) {
        if leases != 0 {
            let prior = self
                .counts
                .fetch_sub(u64::from(frames) * FRAME_UNIT + u64::from(leases), Relaxed);
            debug_assert!(prior as u32 >= leases && (prior >> 32) as u32 >= frames);
        }
    }

    pub(super) fn headroom(&self) -> u32 {
        let counts = self.counts.load(Relaxed);
        (self.pinned_frames - (counts >> 32) as u32).min(self.pin_leases - counts as u32)
    }

    fn check_counts(&self, counts: u64, new_frame: bool) -> Result<(), FrameCacheDenial> {
        let leases = counts as u32;
        if leases == self.pin_leases {
            return Err(FrameCacheDenial::PinLeasesExceeded {
                current: leases,
                limit: self.pin_leases,
            });
        }
        let frames = (counts >> 32) as u32;
        if new_frame && frames == self.pinned_frames {
            return Err(FrameCacheDenial::PinnedFramesExceeded {
                current: frames,
                limit: self.pinned_frames,
            });
        }
        Ok(())
    }
}
