//! Clock readings and positive clock spans.

use std::num::NonZeroU64;

/// A reading of the caller's monotonic clock, in the caller's unit.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Tick(u64, u16);

impl Tick {
    pub const ZERO: Self = Self(0, 0);

    pub const fn new(raw: u64) -> Self {
        Self(raw, 0)
    }

    pub const fn get(self) -> u64 {
        self.0
    }

    /// Native elapsed nanoseconds on a microsecond clock. Keep the fraction
    /// for completion admission even though get() floors the elapsed tick.
    pub fn from_nanos(elapsed: u128) -> Option<Self> {
        let tick = Self(
            u64::try_from(elapsed / 1000).ok()?,
            u16::try_from(elapsed % 1000).ok()?,
        );
        tick.ceiling()?;
        Some(tick)
    }

    /// Whole ticks since an earlier reading, accounting for a partial tick.
    pub(super) fn elapsed_since(self, earlier: Self) -> u64 {
        self.0
            .saturating_sub(earlier.0)
            .saturating_sub(u64::from(self.1 < earlier.1))
    }

    /// Round the absolute boundary, never the start or the delay.
    pub fn ceiling(self) -> Option<Self> {
        self.0.checked_add(u64::from(self.1 != 0)).map(Self::new)
    }

    /// Convert a wake back to the driver's native origin.
    pub fn wake_nanos(self, origin: u64) -> Option<u64> {
        origin.checked_add(self.ceiling()?.get().checked_mul(1000)?)
    }

    /// A checked deadline in the caller's unit, preserving native precision.
    pub fn after(self, span: TickSpan) -> Option<Self> {
        let end = Self(self.0.checked_add(span.get())?, self.1);
        end.ceiling()?;
        Some(end)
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
