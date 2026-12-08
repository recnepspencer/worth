//! The coupled Store storage budget, validated once at runtime admission.
//!
//! Chunking, WAL append, WAL segment rollover, checkpoint triggering, hard WAL
//! backpressure and the resident frame cache each bound bytes the others must
//! accommodate. Validating them together, before any file is opened or
//! created, means no later commit can find two budgets that disagree.
//!
//! `specs/lean/store_budget_envelope/StoreBudgetEnvelope.lean` mirrors
//! [`StorageBudgetEnvelope::validate`] and proves that it accepts exactly the
//! configurations satisfying the four coupled inequalities.

use std::fmt;

/// Smallest chunk the envelope admits.
pub const MIN_STORAGE_CHUNK_BYTES: u64 = 64 << 10;

/// Raw, unvalidated storage budget a caller declares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorageBudgetConfig {
    pub wal_segment_bytes: u64,
    pub wal_append_limit_bytes: u64,
    pub max_chunk_bytes: u64,
    pub checkpoint_trigger_wal_bytes: u64,
    pub hard_wal_backpressure_bytes: u64,
    pub frame_cache_bytes: u64,
}

impl StorageBudgetConfig {
    /// The Store's default budget: a 64 MiB WAL segment, half of it as one
    /// physical append, 1 MiB chunks, a 512 MiB uncheckpointed WAL tail, a
    /// 1 GiB recovery WAL bound and the canonical 64 MiB resident frame cache.
    pub const DEFAULT: Self = Self {
        wal_segment_bytes: 64 << 20,
        wal_append_limit_bytes: 32 << 20,
        max_chunk_bytes: 1 << 20,
        checkpoint_trigger_wal_bytes: 512 << 20,
        hard_wal_backpressure_bytes: 1 << 30,
        frame_cache_bytes: 64 << 20,
    };
}

impl Default for StorageBudgetConfig {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// A storage budget whose coupled inequalities all hold.
///
/// Its fields are private: the only way to hold one is
/// [`StorageBudgetEnvelope::validate`] (or the validated [`Self::DEFAULT`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorageBudgetEnvelope {
    wal_segment_bytes: u64,
    wal_append_limit_bytes: u64,
    max_chunk_bytes: u64,
    checkpoint_trigger_wal_bytes: u64,
    hard_wal_backpressure_bytes: u64,
    frame_cache_bytes: u64,
}

/// The first coupled inequality a declared budget violates, in check order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetEnvelopeDenial {
    /// `max_chunk_bytes < 64 KiB`.
    ChunkBelowMinimum { max_chunk_bytes: u64, minimum: u64 },
    /// `wal_append_limit_bytes < max_chunk_bytes`.
    ChunkExceedsAppendLimit {
        max_chunk_bytes: u64,
        wal_append_limit_bytes: u64,
    },
    /// `wal_segment_bytes / 2 < wal_append_limit_bytes`.
    AppendLimitExceedsHalfSegment {
        wal_append_limit_bytes: u64,
        wal_segment_bytes: u64,
    },
    /// `checkpoint_trigger_wal_bytes < wal_segment_bytes`.
    CheckpointTriggerBelowSegment {
        checkpoint_trigger_wal_bytes: u64,
        wal_segment_bytes: u64,
    },
    /// `hard_wal_backpressure_bytes < checkpoint_trigger_wal_bytes + wal_segment_bytes`.
    BackpressureBelowTriggerPlusSegment {
        hard_wal_backpressure_bytes: u64,
        required: u128,
    },
    /// `frame_cache_bytes < 4 * max_chunk_bytes`.
    FrameCacheBelowWorkingSet {
        frame_cache_bytes: u64,
        required: u128,
    },
}

impl StorageBudgetEnvelope {
    /// The validated default envelope; validation runs at compile time.
    pub const DEFAULT: Self = match Self::validate(StorageBudgetConfig::DEFAULT) {
        Ok(envelope) => envelope,
        Err(_) => panic!("the default storage budget satisfies every coupled inequality"),
    };

    /// Admits `raw` only when all coupled inequalities hold:
    ///   1. `64 KiB <= max_chunk_bytes <= wal_append_limit_bytes <= wal_segment_bytes / 2`
    ///   2. `checkpoint_trigger_wal_bytes >= wal_segment_bytes`
    ///   3. `hard_wal_backpressure_bytes >= checkpoint_trigger_wal_bytes + wal_segment_bytes`
    ///   4. `frame_cache_bytes >= 4 * max_chunk_bytes`
    ///
    /// Sums and products are taken in `u128`, so no declared value overflows.
    pub const fn validate(raw: StorageBudgetConfig) -> Result<Self, BudgetEnvelopeDenial> {
        let StorageBudgetConfig {
            wal_segment_bytes,
            wal_append_limit_bytes,
            max_chunk_bytes,
            checkpoint_trigger_wal_bytes,
            hard_wal_backpressure_bytes,
            frame_cache_bytes,
        } = raw;
        if max_chunk_bytes < MIN_STORAGE_CHUNK_BYTES {
            return Err(BudgetEnvelopeDenial::ChunkBelowMinimum {
                max_chunk_bytes,
                minimum: MIN_STORAGE_CHUNK_BYTES,
            });
        }
        if wal_append_limit_bytes < max_chunk_bytes {
            return Err(BudgetEnvelopeDenial::ChunkExceedsAppendLimit {
                max_chunk_bytes,
                wal_append_limit_bytes,
            });
        }
        if wal_segment_bytes / 2 < wal_append_limit_bytes {
            return Err(BudgetEnvelopeDenial::AppendLimitExceedsHalfSegment {
                wal_append_limit_bytes,
                wal_segment_bytes,
            });
        }
        if checkpoint_trigger_wal_bytes < wal_segment_bytes {
            return Err(BudgetEnvelopeDenial::CheckpointTriggerBelowSegment {
                checkpoint_trigger_wal_bytes,
                wal_segment_bytes,
            });
        }
        let backpressure_floor = checkpoint_trigger_wal_bytes as u128 + wal_segment_bytes as u128;
        if (hard_wal_backpressure_bytes as u128) < backpressure_floor {
            return Err(BudgetEnvelopeDenial::BackpressureBelowTriggerPlusSegment {
                hard_wal_backpressure_bytes,
                required: backpressure_floor,
            });
        }
        let working_set = 4 * max_chunk_bytes as u128;
        if (frame_cache_bytes as u128) < working_set {
            return Err(BudgetEnvelopeDenial::FrameCacheBelowWorkingSet {
                frame_cache_bytes,
                required: working_set,
            });
        }
        Ok(Self {
            wal_segment_bytes,
            wal_append_limit_bytes,
            max_chunk_bytes,
            checkpoint_trigger_wal_bytes,
            hard_wal_backpressure_bytes,
            frame_cache_bytes,
        })
    }

    pub const fn wal_segment_bytes(&self) -> u64 {
        self.wal_segment_bytes
    }

    pub const fn wal_append_limit_bytes(&self) -> u64 {
        self.wal_append_limit_bytes
    }

    pub const fn max_chunk_bytes(&self) -> u64 {
        self.max_chunk_bytes
    }

    pub const fn checkpoint_trigger_wal_bytes(&self) -> u64 {
        self.checkpoint_trigger_wal_bytes
    }

    pub const fn hard_wal_backpressure_bytes(&self) -> u64 {
        self.hard_wal_backpressure_bytes
    }

    pub const fn frame_cache_bytes(&self) -> u64 {
        self.frame_cache_bytes
    }

    /// Maximum bytes held by open and finished relational blob stagings in a Home.
    /// The ceiling is capped at one GiB and follows a tighter admitted Home budget.
    pub const fn relational_blob_staging_bytes(&self) -> u64 {
        let ceiling = 1 << 30;
        if self.hard_wal_backpressure_bytes < ceiling {
            self.hard_wal_backpressure_bytes
        } else {
            ceiling
        }
    }

    /// Returns the raw configuration corresponding to this validated envelope.
    pub const fn to_config(self) -> StorageBudgetConfig {
        StorageBudgetConfig {
            wal_segment_bytes: self.wal_segment_bytes,
            wal_append_limit_bytes: self.wal_append_limit_bytes,
            max_chunk_bytes: self.max_chunk_bytes,
            checkpoint_trigger_wal_bytes: self.checkpoint_trigger_wal_bytes,
            hard_wal_backpressure_bytes: self.hard_wal_backpressure_bytes,
            frame_cache_bytes: self.frame_cache_bytes,
        }
    }

    pub(in crate::physical_runtime) const fn check_serving_policies(
        self,
        wal_segment_bytes: u64,
        wal_append_limit_bytes: u64,
        retained_wal_tail_bytes: u64,
        frame_cache_bytes: u64,
    ) -> Result<(), StorageBudgetMismatch> {
        if wal_segment_bytes != self.wal_segment_bytes {
            return Err(StorageBudgetMismatch::WalSegmentBytes {
                declared: wal_segment_bytes,
                budgeted: self.wal_segment_bytes,
            });
        }
        if wal_append_limit_bytes > self.wal_append_limit_bytes {
            return Err(StorageBudgetMismatch::WalAppendLimitBytes {
                declared: wal_append_limit_bytes,
                budgeted: self.wal_append_limit_bytes,
            });
        }
        if retained_wal_tail_bytes > self.checkpoint_trigger_wal_bytes {
            return Err(StorageBudgetMismatch::RetainedWalTailBytes {
                declared: retained_wal_tail_bytes,
                budgeted: self.checkpoint_trigger_wal_bytes,
            });
        }
        if frame_cache_bytes != self.frame_cache_bytes {
            return Err(StorageBudgetMismatch::FrameCacheBytes {
                declared: frame_cache_bytes,
                budgeted: self.frame_cache_bytes,
            });
        }
        Ok(())
    }
}

/// One serving policy dimension that disagrees with the runtime's admitted
/// [`StorageBudgetEnvelope`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageBudgetMismatch {
    WalSegmentBytes { declared: u64, budgeted: u64 },
    WalAppendLimitBytes { declared: u64, budgeted: u64 },
    RetainedWalTailBytes { declared: u64, budgeted: u64 },
    FrameCacheBytes { declared: u64, budgeted: u64 },
}

impl fmt::Display for StorageBudgetMismatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WalSegmentBytes { declared, budgeted } => write!(
                formatter,
                "declared WAL segment limit {declared} B does not match budgeted {budgeted} B"
            ),
            Self::WalAppendLimitBytes { declared, budgeted } => write!(
                formatter,
                "declared WAL append limit {declared} B exceeds budgeted {budgeted} B"
            ),
            Self::RetainedWalTailBytes { declared, budgeted } => write!(
                formatter,
                "declared retained WAL tail {declared} B exceeds budgeted checkpoint trigger {budgeted} B"
            ),
            Self::FrameCacheBytes { declared, budgeted } => write!(
                formatter,
                "declared frame cache {declared} B does not match budgeted {budgeted} B"
            ),
        }
    }
}

impl std::error::Error for StorageBudgetMismatch {}

impl Default for StorageBudgetEnvelope {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl fmt::Display for BudgetEnvelopeDenial {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ChunkBelowMinimum {
                max_chunk_bytes,
                minimum,
            } => write!(formatter, "max chunk {max_chunk_bytes} B is below {minimum} B"),
            Self::ChunkExceedsAppendLimit {
                max_chunk_bytes,
                wal_append_limit_bytes,
            } => write!(
                formatter,
                "max chunk {max_chunk_bytes} B exceeds the WAL append limit {wal_append_limit_bytes} B"
            ),
            Self::AppendLimitExceedsHalfSegment {
                wal_append_limit_bytes,
                wal_segment_bytes,
            } => write!(
                formatter,
                "WAL append limit {wal_append_limit_bytes} B exceeds half of the {wal_segment_bytes} B WAL segment"
            ),
            Self::CheckpointTriggerBelowSegment {
                checkpoint_trigger_wal_bytes,
                wal_segment_bytes,
            } => write!(
                formatter,
                "checkpoint trigger {checkpoint_trigger_wal_bytes} B is below one {wal_segment_bytes} B WAL segment"
            ),
            Self::BackpressureBelowTriggerPlusSegment {
                hard_wal_backpressure_bytes,
                required,
            } => write!(
                formatter,
                "hard WAL backpressure {hard_wal_backpressure_bytes} B is below trigger plus one segment ({required} B)"
            ),
            Self::FrameCacheBelowWorkingSet {
                frame_cache_bytes,
                required,
            } => write!(
                formatter,
                "frame cache {frame_cache_bytes} B is below four max chunks ({required} B)"
            ),
        }
    }
}

impl std::error::Error for BudgetEnvelopeDenial {}

#[cfg(test)]
mod enforcement_tests;
#[cfg(test)]
mod tests;
