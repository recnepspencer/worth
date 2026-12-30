//! Programmable crash points for [`crate::RamMedia`].
//!
//! A plan names one media operation and what happens there. When it fires,
//! the disk loses everything volatile (as on power loss) and the handle
//! refuses every later operation with [`crate::Error::Crashed`]; a test then
//! reopens the same [`crate::RamDisk`] through a fresh handle.
//!
//! The crash points a storage engine must survive are all one plan away:
//! before a WAL append (`crash_at(MediaOp::Append, n, CrashBefore)`), a torn
//! append (`TornWrite`), before a sync (`crash_at(MediaOp::Sync, ..)`),
//! before or after a manifest publication (`MediaOp::AtomicReplace` with
//! `CrashBefore` or `CrashAfter`), and between the recovery epoch reservation
//! and the WAL tail truncation (`crash_at(MediaOp::Truncate, 1, CrashBefore)`
//! during an open).

use crate::MediaOp;

/// What happens at the operation a plan names.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FaultEffect {
    VisibleReplaceSyncFailure,
    /// The operation never happens.
    CrashBefore,
    /// The operation completes, then the device loses power.
    CrashAfter,
    /// A write or append lands only its first `keep` bytes, which reach the
    /// platter; then the device loses power. On other operations it acts as
    /// `CrashBefore`.
    TornWrite {
        keep: usize,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Trigger {
    Never,
    Nth { op: MediaOp, nth: u64 },
    Step(u64),
    Mutation(u64),
}

/// Where a [`crate::RamMedia`] crashes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FaultPlan {
    trigger: Trigger,
    effect: FaultEffect,
}

impl Default for FaultPlan {
    fn default() -> Self {
        Self::none()
    }
}

impl FaultPlan {
    /// Never crashes.
    pub const fn none() -> Self {
        Self {
            trigger: Trigger::Never,
            effect: FaultEffect::CrashBefore,
        }
    }

    /// Crashes at the `nth` (from 1) operation of kind `op`.
    pub const fn crash_at(op: MediaOp, nth: u64, effect: FaultEffect) -> Self {
        Self {
            trigger: Trigger::Nth { op, nth },
            effect,
        }
    }

    /// Crashes at the nth write, append, flush or namespace change, ignoring reads.
    pub const fn crash_at_mutation(nth: u64, effect: FaultEffect) -> Self {
        Self {
            trigger: Trigger::Mutation(nth),
            effect,
        }
    }

    /// Crashes at the `step`-th (from 1) operation of any kind.
    pub const fn crash_at_step(step: u64, effect: FaultEffect) -> Self {
        Self {
            trigger: Trigger::Step(step),
            effect,
        }
    }
}

/// The per-handle count a plan is matched against.
#[derive(Default)]
pub(super) struct FaultClock {
    steps: u64,
    mutations: u64,
    per_op: std::collections::BTreeMap<MediaOp, u64>,
    crashed: bool,
}

/// What the media must do for the operation being counted.
pub(super) enum FaultAction {
    Proceed,
    Crash(FaultEffect),
    Dead,
}

impl FaultClock {
    pub(crate) fn crashed(&self) -> bool {
        self.crashed
    }

    pub(super) fn mark_crashed(&mut self) {
        self.crashed = true;
    }

    /// Counts one operation and decides whether the plan fires on it.
    pub(super) fn tick(&mut self, plan: &FaultPlan, op: MediaOp) -> FaultAction {
        if self.crashed {
            return FaultAction::Dead;
        }
        self.steps += 1;
        let count = self.per_op.entry(op).or_insert(0);
        *count += 1;
        let fires = match plan.trigger {
            Trigger::Never => false,
            Trigger::Nth { op: wanted, nth } => wanted == op && *count == nth,
            Trigger::Step(step) => self.steps == step,
            Trigger::Mutation(nth) => match op {
                MediaOp::Read | MediaOp::Lock | MediaOp::List | MediaOp::Stat => false,
                MediaOp::Write
                | MediaOp::Append
                | MediaOp::Sync
                | MediaOp::SyncNamespace
                | MediaOp::AtomicReplace
                | MediaOp::Truncate
                | MediaOp::Remove => {
                    self.mutations += 1;
                    self.mutations == nth
                }
            },
        };
        if fires {
            FaultAction::Crash(plan.effect)
        } else {
            FaultAction::Proceed
        }
    }
}
