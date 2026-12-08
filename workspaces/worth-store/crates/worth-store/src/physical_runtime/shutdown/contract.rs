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

/// The runtime released its resources, but durable state requires inspection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShutdownFailure {
    InspectionRequired,
    ReleaseUnconfirmed(worth_store_physical_backend::OwnershipReleaseOutcome),
}

impl ShutdownFailure {
    pub const fn disposition(self) -> RefusalDisposition {
        RefusalDisposition::MediaOrIntegrityFault
    }
}

impl std::fmt::Display for ShutdownFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InspectionRequired => formatter.write_str("Store shutdown requires inspection"),
            Self::ReleaseUnconfirmed(release) => write!(
                formatter,
                "Store media release was unconfirmed: {release:?}"
            ),
        }
    }
}

impl std::error::Error for ShutdownFailure {}
