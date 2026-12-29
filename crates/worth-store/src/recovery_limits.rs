//! Aggregate bounds shared by offline archive and replica recovery.

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoveryLimits {
    pub max_parts: u64,
    pub max_bytes: u64,
    pub max_depth: usize,
    pub max_logical_bytes: u64,
    pub max_entries: u64,
}

impl Default for RecoveryLimits {
    fn default() -> Self {
        Self {
            max_parts: 1_000_000,
            max_bytes: 1 << 30,
            max_depth: 128,
            max_logical_bytes: 1 << 34,
            max_entries: 100_000_000,
        }
    }
}
