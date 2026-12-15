//! Clock readings and positive clock spans.

use std::num::NonZeroU64;
use std::time::Duration;

const MICROS_PER_SEC: u64 = 1_000_000;
const MICROS_PER_MILLI: u64 = 1_000;
const NANOS_PER_MICRO: u32 = 1_000;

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

    /// `secs` seconds on a microsecond clock, or `None` for zero or a span
    /// past `u64` microseconds.
    pub const fn from_secs(secs: u64) -> Option<Self> {
        match secs.checked_mul(MICROS_PER_SEC) {
            Some(micros) => Self::new(micros),
            None => None,
        }
    }

    /// `millis` milliseconds on a microsecond clock, or `None` for zero or
    /// a span past `u64` microseconds.
    pub const fn from_millis(millis: u64) -> Option<Self> {
        match millis.checked_mul(MICROS_PER_MILLI) {
            Some(micros) => Self::new(micros),
            None => None,
        }
    }

    /// `duration` on a microsecond clock exactly: `None` unless it is
    /// positive, whole microseconds and fits `u64`. For configured spans.
    pub fn from_whole_micros(duration: Duration) -> Option<Self> {
        if !duration.subsec_nanos().is_multiple_of(NANOS_PER_MICRO) {
            return None;
        }
        Self::new(u64::try_from(duration.as_micros()).ok()?)
    }

    /// `duration` on a microsecond clock, rounded up so a timeout never
    /// fires early: a positive fraction of a tick is [`TickSpan::ONE`].
    /// `None` for [`Duration::ZERO`] and for a span past `u64`
    /// microseconds, which no tick could end; an unbounded wait is
    /// spelled by its owner, not by a saturated span.
    pub fn from_duration_ceil(duration: Duration) -> Option<Self> {
        let fraction = !duration.subsec_nanos().is_multiple_of(NANOS_PER_MICRO);
        let micros = duration.as_micros() + u128::from(fraction);
        Self::new(u64::try_from(micros).ok()?)
    }

    /// This span `factor` times over, saturating.
    pub(crate) const fn times(self, factor: u64) -> Self {
        match NonZeroU64::new(self.0.get().saturating_mul(factor)) {
            Some(raw) => Self(raw),
            None => self,
        }
    }
}
