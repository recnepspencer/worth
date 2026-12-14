//! Disks that fail at a drawn operation, and the errors a call answers
//! when one failed under it.

use dst_court::Rng;
use worth_relational::Error;
use worth_store::{Error as StoreError, FaultEffect, FaultPlan};

/// A crash within the next `operations` disk operations.
pub(super) fn crash_within(rng: &mut Rng, operations: u64) -> FaultPlan {
    let effect = *rng
        .pick(&[
            FaultEffect::CrashBefore,
            FaultEffect::CrashAfter,
            FaultEffect::TornWrite { keep: 9 },
        ])
        .expect("the pool is not empty");
    FaultPlan::crash_at_step(1 + rng.below(operations), effect)
}

/// Whether the disk failed under the call.
pub(super) fn crashed(error: &Error) -> bool {
    match error {
        Error::OutcomeUnknown(cause) => crashed(cause),
        Error::Store(StoreError::Crashed) | Error::Poisoned => true,
        _ => false,
    }
}
