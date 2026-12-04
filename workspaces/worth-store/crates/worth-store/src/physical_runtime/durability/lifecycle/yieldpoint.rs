use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Clone)]
pub struct PhysicalMutationPauseGate {
    checkpoint: PhysicalMutationCheckpoint,
    shared: Arc<PhysicalMutationPauseState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PhysicalMutationCheckpoint {
    BeforeEffectCutover,
    /// A root-changing original is waiting behind another active publication.
    PublicationAdmissionContended,
    /// Pending publication is registered and growth headroom is charged,
    /// immediately before the first WAL append.
    BeforeWalAppend,
    AfterGroupSeal,
    AfterWalDurability,
    /// A writeback claim and scheduler admission are live, immediately before
    /// the physical writeback effect begins.
    AfterWritebackAdmissionBeforeEffect,
    /// A packed-arena range write is scheduler-admitted after an earlier frame
    /// settled, immediately before this frame's physical effect begins.
    AfterArenaWriteAdmissionBeforeEffect,
    /// A data frame has settled and released its transient residency claims,
    /// before admission of the next frame.
    AfterDataFrameSettlement,
    DuringDataSettlement,
    AfterDataSettlement,
    DuringRootPublication,
    AfterRootReplacement,
    /// A WAL-first commit installed its committed root in memory, before its
    /// acknowledgement; nothing of it is on media except the WAL frame.
    AfterCommittedRootAdvance,
    /// A checkpoint wrote back part of the committed chain's frames, before
    /// the rest and before any root naming them is published.
    DuringCheckpointFrameWriteback,
    BeforeTerminalFinalization,
    /// Journal settlement is retained, before releasing its visible terminal.
    BeforeJournalTerminalVisibility,
    RuntimeClosingMarked,
}

struct PhysicalMutationPauseState {
    progress: Mutex<PhysicalMutationPauseProgress>,
    changed: Condvar,
}

struct PhysicalMutationPauseProgress {
    arrived: bool,
    released: bool,
    #[cfg(feature = "certification-test-authority")]
    panic_on_release: bool,
}

pub(super) struct PhysicalMutationYieldpointOwner {
    gates: Mutex<HashMap<PhysicalMutationCheckpoint, PhysicalMutationPauseGate>>,
}

impl PhysicalMutationYieldpointOwner {
    pub(super) fn new() -> Self {
        Self {
            gates: Mutex::new(HashMap::new()),
        }
    }

    pub(super) fn install(
        &self,
        checkpoint: PhysicalMutationCheckpoint,
    ) -> PhysicalMutationPauseGate {
        let gate = PhysicalMutationPauseGate::new(checkpoint);
        self.gates
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(checkpoint, gate.clone());
        gate
    }

    pub(super) fn pause(&self, checkpoint: PhysicalMutationCheckpoint) {
        let gate = self
            .gates
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&checkpoint)
            .cloned();
        if let Some(gate) = gate {
            gate.arrive_and_wait();
        }
    }
}

impl PhysicalMutationPauseGate {
    fn new(checkpoint: PhysicalMutationCheckpoint) -> Self {
        Self {
            checkpoint,
            shared: Arc::new(PhysicalMutationPauseState {
                progress: Mutex::new(PhysicalMutationPauseProgress {
                    arrived: false,
                    released: false,
                    #[cfg(feature = "certification-test-authority")]
                    panic_on_release: false,
                }),
                changed: Condvar::new(),
            }),
        }
    }

    pub const fn checkpoint(&self) -> PhysicalMutationCheckpoint {
        self.checkpoint
    }

    pub fn await_arrival(&self) -> bool {
        let deadline = worth_execution::MonotonicClock::system().now() + Duration::from_secs(5);
        let mut progress = self
            .shared
            .progress
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        while !progress.arrived {
            let Some(remaining) =
                deadline.checked_duration_since(worth_execution::MonotonicClock::system().now())
            else {
                return false;
            };
            let (next, wait) = self
                .shared
                .changed
                .wait_timeout(progress, remaining)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            progress = next;
            if wait.timed_out() && !progress.arrived {
                return false;
            }
        }
        true
    }

    pub fn release(&self) {
        let mut progress = self
            .shared
            .progress
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        progress.released = true;
        self.shared.changed.notify_all();
    }

    /// Unwinds workers paused at this gate through the real settlement path.
    #[cfg(feature = "certification-test-authority")]
    pub fn certification_release_with_worker_panic(&self) {
        let mut progress = self
            .shared
            .progress
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        progress.panic_on_release = true;
        progress.released = true;
        self.shared.changed.notify_all();
    }

    fn arrive_and_wait(&self) {
        let mut progress = self
            .shared
            .progress
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        progress.arrived = true;
        self.shared.changed.notify_all();
        while !progress.released {
            progress = self
                .shared
                .changed
                .wait(progress)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        #[cfg(feature = "certification-test-authority")]
        if progress.panic_on_release {
            drop(progress);
            panic!("certification mutation worker unwind");
        }
    }
}
#[cfg(test)]
#[path = "yieldpoint_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
