//! Clock readings and positive clock spans.

use std::num::NonZeroU64;

/// A reading of the caller's monotonic clock, in the caller's unit.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Tick(u64);

impl Tick {
    pub const ZERO: Self = Self(0);

    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u64 {
        self.0
    }

    /// The reading `span` later, saturating at the clock's last reading.
    pub const fn after(self, span: TickSpan) -> Self {
        Self(self.0.saturating_add(span.get()))
    }
}

/// A positive length of clock time. A zero span is unrepresentable, so no
/// gate, timeout or backoff can be configured to fire before it starts.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct TickSpan(NonZeroU64);

impl TickSpan {
    pub const ONE: Self = Self(NonZeroU64::MIN);

    /// The span of `raw` ticks, or `None` for zero.
    pub const fn new(raw: u64) -> Option<Self> {
        match NonZeroU64::new(raw) {
            Some(raw) => Some(Self(raw)),
            None => None,
        }
    }

    pub const fn get(self) -> u64 {
        self.0.get()
    }

    /// This span `factor` times over, saturating.
    pub(crate) const fn times(self, factor: u64) -> Self {
        match NonZeroU64::new(self.0.get().saturating_mul(factor)) {
            Some(raw) => Self(raw),
            None => self,
        }
    }
}
