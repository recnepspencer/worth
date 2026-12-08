//! Finite checked scheduling policy; it never grants payload or coverage authority.
use std::num::NonZeroU64;
use worth_store::physical_runtime::StorageBudgetEnvelope;

/// Where an installed Home's automatic checkpoints run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MaintenanceExecutionMode {
    /// One persistent Home-owned worker runs due checkpoints while commits
    /// keep appending to the WAL. A commit waits only once uncovered WAL
    /// reaches the hard backpressure bound.
    BackgroundBounded,
    /// The threshold-crossing commit runs the due checkpoint before it
    /// returns: deterministic serial upkeep for fault and single-thread use.
    SynchronousOnCommit,
}

/// Default hard WAL bound as a multiple of an explicit checkpoint trigger.
const DEFAULT_HARD_WAL_MULTIPLE: u64 = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ApplicationHomeCheckpointLimits {
    entries: NonZeroU64,
    payload_bytes: NonZeroU64,
    wal_bytes: Option<NonZeroU64>,
    hard_wal_backpressure_bytes: Option<NonZeroU64>,
    maintenance_mode: MaintenanceExecutionMode,
    maintenance_work: NonZeroU64,
    maintenance_memory_bytes: NonZeroU64,
}
impl ApplicationHomeCheckpointLimits {
    /// The owner-reported allocation bill for the joined maintenance worker.
    /// Payload capture needs additional memory beyond this installation floor.
    pub fn maintenance_control_memory_bytes(
    ) -> Result<NonZeroU64, super::ApplicationHomeCheckpointDenial> {
        super::maintenance::control_memory_bytes()
    }

    pub const fn new(entries: NonZeroU64, payload_bytes: NonZeroU64) -> Self {
        Self {
            entries,
            payload_bytes,
            wal_bytes: None,
            hard_wal_backpressure_bytes: None,
            maintenance_mode: MaintenanceExecutionMode::BackgroundBounded,
            maintenance_work: NonZeroU64::new(1 << 30).expect("finite maintenance work default"),
            maintenance_memory_bytes: NonZeroU64::new(256 << 20)
                .expect("finite maintenance memory default"),
        }
    }
    /// Automatic upkeep owns this allowance independently of application calls.
    /// Explicit checkpoint and recovery calls retain their invoking request.
    /// Counted work and memory bound upkeep and close capture; no wall-clock
    /// deadline can refuse them.
    pub const fn with_maintenance_allowance(
        mut self,
        work: NonZeroU64,
        memory_bytes: NonZeroU64,
    ) -> Self {
        self.maintenance_work = work;
        self.maintenance_memory_bytes = memory_bytes;
        self
    }
    /// Physical WAL bytes written since the last completed checkpoint that make
    /// the next one due. Journal payload undercounts the WAL a commit writes, so
    /// this bounds the WAL tail directly. The default is one Home WAL segment,
    /// and the Home's checkpoint trigger caps any override.
    pub const fn with_wal_bytes(mut self, wal_bytes: NonZeroU64) -> Self {
        self.wal_bytes = Some(wal_bytes);
        self
    }
    pub const fn wal_bytes(self) -> NonZeroU64 {
        NonZeroU64::new(self.effective_wal_bytes(StorageBudgetEnvelope::DEFAULT))
            .expect("nonzero WAL trigger")
    }
    pub(crate) const fn effective_wal_bytes(self, budget: StorageBudgetEnvelope) -> u64 {
        let requested = match self.wal_bytes {
            Some(bytes) => bytes.get(),
            None => budget.wal_segment_bytes(),
        };
        let ceiling = budget.checkpoint_trigger_wal_bytes();
        if requested > ceiling {
            ceiling
        } else {
            requested
        }
    }
    /// Uncovered WAL bytes at which a commit waits for background upkeep to
    /// complete a checkpoint. An explicit WAL trigger defaults this bound to
    /// four times its effective value. With both settings omitted, it defaults
    /// to the Home's hard WAL bound. The resolved value stays between the
    /// effective trigger and the Home's hard WAL bound.
    pub const fn with_hard_wal_backpressure_bytes(mut self, bytes: NonZeroU64) -> Self {
        self.hard_wal_backpressure_bytes = Some(bytes);
        self
    }
    pub const fn hard_wal_backpressure_bytes(self) -> NonZeroU64 {
        NonZeroU64::new(self.effective_hard_wal_backpressure_bytes(StorageBudgetEnvelope::DEFAULT))
            .expect("nonzero WAL backpressure")
    }
    pub(crate) const fn effective_hard_wal_backpressure_bytes(
        self,
        budget: StorageBudgetEnvelope,
    ) -> u64 {
        let ceiling = budget.hard_wal_backpressure_bytes();
        let trigger = self.effective_wal_bytes(budget);
        let requested = match self.hard_wal_backpressure_bytes {
            Some(bytes) => bytes.get(),
            None if self.wal_bytes.is_some() => trigger.saturating_mul(DEFAULT_HARD_WAL_MULTIPLE),
            None => ceiling,
        };
        if requested < trigger {
            trigger
        } else if requested > ceiling {
            ceiling
        } else {
            requested
        }
    }
    pub const fn with_maintenance_mode(mut self, mode: MaintenanceExecutionMode) -> Self {
        self.maintenance_mode = mode;
        self
    }
    pub const fn maintenance_mode(self) -> MaintenanceExecutionMode {
        self.maintenance_mode
    }
    pub const fn maintenance_work(self) -> NonZeroU64 {
        self.maintenance_work
    }
    pub const fn maintenance_memory_bytes(self) -> NonZeroU64 {
        self.maintenance_memory_bytes
    }
    pub const fn entries(self) -> NonZeroU64 {
        self.entries
    }
    pub const fn payload_bytes(self) -> NonZeroU64 {
        self.payload_bytes
    }
}
impl Default for ApplicationHomeCheckpointLimits {
    fn default() -> Self {
        Self::new(
            NonZeroU64::new(4096).expect("finite nonzero default"),
            NonZeroU64::new(64 << 20).expect("finite nonzero default"),
        )
    }
}
