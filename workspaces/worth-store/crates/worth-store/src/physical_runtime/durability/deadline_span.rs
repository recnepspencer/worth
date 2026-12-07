//! The nonzero millisecond span a Store request or group may wait.
use std::num::NonZeroU64;

/// A nonzero span of milliseconds. Requests carry it as a relative bound;
/// owners that wait anchor it to their own monotonic clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PhysicalDeadlineSpan(NonZeroU64);

impl PhysicalDeadlineSpan {
    /// A span of `milliseconds`; `None` for zero.
    pub const fn milliseconds(milliseconds: u64) -> Option<Self> {
        match NonZeroU64::new(milliseconds) {
            Some(span) => Some(Self(span)),
            None => None,
        }
    }

    pub const fn from_nonzero(milliseconds: NonZeroU64) -> Self {
        Self(milliseconds)
    }

    pub const fn get(self) -> u64 {
        self.0.get()
    }
}
