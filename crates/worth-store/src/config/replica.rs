//! Replica recovery policy and immutable multipart framing limits.

use worth_id::usize_to_u64;

use crate::{Error, RecoveryLimits, MAX_PROTOCOL_COMMIT_BYTES};

/// The most stream bytes one part carries.
pub const REPLICA_PART_BYTES: usize = 16 << 20;
/// `previous || point || frame length` ahead of an extension's frame.
pub(crate) const EXTENSION_HEAD: usize = 44 + 44 + 4;

fn record_bytes() -> u64 {
    crate::wal::max_wire_bytes(MAX_PROTOCOL_COMMIT_BYTES) + usize_to_u64(EXTENSION_HEAD)
}

/// Default number of imported records between automatic replica checkpoints.
pub const DEFAULT_REPLICA_CHECKPOINT_EVERY_RECORDS: usize = 1024;

/// Recovery budgets apply independently on the sender and receiver. The
/// physical budget covers a packed checkpoint or a record's blob closure.
/// The original WAL record retains its own protocol bound.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReplicaConfig {
    checkpoint_every_records: usize,
    max_parts: u64,
    max_bytes: u64,
    max_logical_bytes: u64,
}

impl Default for ReplicaConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl ReplicaConfig {
    pub const fn new() -> Self {
        Self {
            checkpoint_every_records: DEFAULT_REPLICA_CHECKPOINT_EVERY_RECORDS,
            max_parts: 32_768,
            max_bytes: 1 << 30,
            max_logical_bytes: 1 << 30,
        }
    }

    /// Bound inventory objects, physical transfer bytes and logical blob
    /// bytes independently. Multipart positions must remain encodable.
    /// An extension's dependency inventory must fit one 32 MiB packet
    /// (roughly one million chunk references before blob metadata).
    pub fn with_recovery_limits(
        mut self,
        max_parts: u64,
        max_bytes: u64,
        max_logical_bytes: u64,
    ) -> Result<Self, Error> {
        if max_parts == 0 || max_parts > u64::from(u32::MAX) {
            return Err(Error::InvalidConfig {
                reason: "invalid replica inventory count",
            });
        }
        if max_bytes == 0
            || max_bytes > u64::from(u32::MAX) * usize_to_u64(REPLICA_PART_BYTES) - record_bytes()
        {
            return Err(Error::InvalidConfig {
                reason: "invalid replica transfer byte limit",
            });
        }
        if max_logical_bytes == 0 {
            return Err(Error::InvalidConfig {
                reason: "replica logical byte limit must be positive",
            });
        }
        self.max_parts = max_parts;
        self.max_bytes = max_bytes;
        self.max_logical_bytes = max_logical_bytes;
        Ok(self)
    }

    pub fn recovery_limits(self) -> RecoveryLimits {
        RecoveryLimits {
            max_parts: self.max_parts,
            max_bytes: self.max_bytes,
            max_logical_bytes: self.max_logical_bytes,
            ..RecoveryLimits::default()
        }
    }

    /// Maximum packed extension, including one protocol-sized WAL record.
    pub fn max_extension_bytes(self) -> u64 {
        record_bytes() + self.max_bytes
    }

    /// Checkpoint the replica and retire covered WAL segments every `records`
    /// imported commits (`0` disables automatic periodic checkpoints).
    #[must_use]
    pub const fn checkpoint_every_records(mut self, records: usize) -> Self {
        self.checkpoint_every_records = records;
        self
    }

    pub const fn checkpoint_interval(self) -> usize {
        self.checkpoint_every_records
    }
}
