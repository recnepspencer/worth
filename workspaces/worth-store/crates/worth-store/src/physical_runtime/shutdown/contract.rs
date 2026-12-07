use crate::physical_runtime::executor::RefusalDisposition;

/// Selects which durability work precedes release of the physical handles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShutdownFlushPolicy {
    /// Flush pending WAL and checkpoint state before releasing handles.
    FlushAndClose,
    /// Drain admitted operations and close without waiting for a checkpoint.
    ImmediateFenceClose,
}

/// The final observations from one successful shutdown of the runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShutdownReport {
    pub already_shut_down: bool,
    /// The number of operations still in flight when admission was fenced.
    pub drained_inflight_ops: u64,
    pub final_materialized_generation: u64,
    pub durable_wal_lsn: u64,
}

/// A refusal before the operation can access physical resources.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShutdownFenceDenial {
    ShuttingDown,
    AlreadyShutDown,
}

impl ShutdownFenceDenial {
    pub const fn disposition(self) -> RefusalDisposition {
        match self {
            Self::ShuttingDown | Self::AlreadyShutDown => {
                RefusalDisposition::CancelledOrShuttingDown
            }
        }
    }
}
