//! Finite checked scheduling policy; it never grants payload or coverage authority.
use std::num::NonZeroU64;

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

/// WAL debt bound as a multiple of the checkpoint trigger when none is set.
const DEFAULT_HARD_WAL_MULTIPLE: u64 = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ApplicationHomeCheckpointLimits {
    entries: NonZeroU64,
    payload_bytes: NonZeroU64,
    wal_bytes: NonZeroU64,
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
            wal_bytes: NonZeroU64::new(crate::open::physical_admission::WAL_SEGMENT_BYTES)
                .expect("nonzero WAL segment"),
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
    /// this bounds the WAL tail directly; the default is one Home WAL segment,
    /// after which a checkpoint lets the closed segment be reclaimed.
    pub const fn with_wal_bytes(mut self, wal_bytes: NonZeroU64) -> Self {
        self.wal_bytes = wal_bytes;
        self
    }
    pub const fn wal_bytes(self) -> NonZeroU64 {
        self.wal_bytes
    }
    /// Uncovered WAL bytes at which a commit waits for background upkeep to
    /// complete a checkpoint, so writers can never outrun it unboundedly.
    /// Never below the trigger; four times the trigger unless set.
    pub const fn with_hard_wal_backpressure_bytes(mut self, bytes: NonZeroU64) -> Self {
        self.hard_wal_backpressure_bytes = Some(bytes);
        self
    }
    pub const fn hard_wal_backpressure_bytes(self) -> NonZeroU64 {
        let bytes = match self.hard_wal_backpressure_bytes {
            Some(bytes) => bytes,
            None => self.wal_bytes.saturating_mul(
                NonZeroU64::new(DEFAULT_HARD_WAL_MULTIPLE).expect("nonzero multiple"),
            ),
        };
        if bytes.get() < self.wal_bytes.get() {
            self.wal_bytes
        } else {
            bytes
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
