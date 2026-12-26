//! Civil dates and UTC instants on the proleptic Gregorian calendar, and
//! the one place a `Duration` becomes microseconds.
//!
//! A span becomes microseconds one of three ways, each named for its use:
//! a configured span (a TTL, a lifetime) must be whole microseconds or it
//! is refused; a transport deadline rounds a fraction up and saturates, so
//! it never fires early and never wraps; a clock reading truncates to the
//! microsecond it falls in, so it never reads the future.
use std::{fmt, str::FromStr, time::Duration};

use crate::Error;

const MICROS_PER_DAY: i64 = 86_400_000_000;
const NANOS_PER_MICRO: u32 = 1_000;
const INVALID_DATE: Error = Error::InvalidText { what: "civil date" };
const DATE_RANGE: Error = Error::OutOfRange { what: "civil date" };
const SUB_MICRO: Error = Error::OutOfRange {
    what: "duration in whole microseconds",
};
const SPAN_RANGE: Error = Error::OutOfRange {
    what: "duration in microseconds",
};
const INSTANT_RANGE: Error = Error::OutOfRange { what: "timestamp" };

/// A calendar day, counted from 1970-01-01.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CivilDate {
    days_from_unix_epoch: i32,
}

/// A UTC instant in microseconds from the Unix epoch.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Timestamp {
    micros_since_unix_epoch: i64,
}

impl Timestamp {
    /// Unsigned key preserving chronological order at microsecond resolution.
    pub fn sort_rank(self) -> u64 {
        self.unix_micros().cast_unsigned() ^ (1 << 63)
    }
    pub fn from_sort_rank(rank: u64) -> Self {
        Self::from_unix_micros((rank ^ (1 << 63)).cast_signed())
    }

    pub const fn from_unix_micros(micros: i64) -> Self {
        Self {
            micros_since_unix_epoch: micros,
        }
    }

    pub const fn unix_micros(self) -> i64 {
        self.micros_since_unix_epoch
    }

    /// The earliest representable instant.
    pub const MIN: Self = Self::from_unix_micros(i64::MIN);
    /// The latest representable instant: a deadline that never passes.
    pub const MAX: Self = Self::from_unix_micros(i64::MAX);
    /// 1970-01-01T00:00:00Z.
    pub const UNIX_EPOCH: Self = Self::from_unix_micros(0);

    /// `duration` in microseconds, refused with [`Error::OutOfRange`] when
    /// it carries a fraction of a microsecond or exceeds `u64`. Every
    /// configured span (a TTL, a lifetime, an interval) passes here, so
    /// none is silently truncated.
    pub fn whole_micros(duration: Duration) -> Result<u64, Error> {
        if !duration.subsec_nanos().is_multiple_of(NANOS_PER_MICRO) {
            return Err(SUB_MICRO);
        }
        u64::try_from(duration.as_micros()).map_err(|_| SPAN_RANGE)
    }

    /// The instant `duration` after this one, refused rather than truncated
    /// or wrapped: see [`Timestamp::whole_micros`].
    pub fn checked_add_whole_micros(self, duration: Duration) -> Result<Self, Error> {
        let micros = i64::try_from(Self::whole_micros(duration)?).map_err(|_| INSTANT_RANGE)?;
        let at = self.micros_since_unix_epoch.checked_add(micros);
        at.map(Self::from_unix_micros).ok_or(INSTANT_RANGE)
    }

    /// The instant `duration` before this one, refused rather than
    /// truncated or wrapped: see [`Timestamp::whole_micros`].
    pub fn checked_sub_whole_micros(self, duration: Duration) -> Result<Self, Error> {
        let micros = i64::try_from(Self::whole_micros(duration)?).map_err(|_| INSTANT_RANGE)?;
        let at = self.micros_since_unix_epoch.checked_sub(micros);
        at.map(Self::from_unix_micros).ok_or(INSTANT_RANGE)
    }

    /// A transport deadline `duration` after this instant. A positive
    /// fraction of a microsecond rounds up, so a deadline never fires
    /// before its span has passed, and overflow saturates at
    /// [`Timestamp::MAX`], a deadline that never passes.
    pub fn saturating_add_duration(self, duration: Duration) -> Self {
        let at = i128::from(self.micros_since_unix_epoch) + ceil_micros(duration);
        Self::from_unix_micros(i64::try_from(at).unwrap_or(i64::MAX))
    }

    /// A cutoff `duration` before this instant, the mirror of
    /// [`Timestamp::saturating_add_duration`]: a fraction rounds the span
    /// up, so the cutoff never lands later than asked, and underflow
    /// saturates at [`Timestamp::MIN`].
    pub fn saturating_sub_duration(self, duration: Duration) -> Self {
        let at = i128::from(self.micros_since_unix_epoch) - ceil_micros(duration);
        Self::from_unix_micros(i64::try_from(at).unwrap_or(i64::MIN))
    }

    /// The reading `elapsed` after this instant, within the microsecond it
    /// falls in: a clock reading truncates, it never rounds into the
    /// future. Refused when it leaves the representable range.
    pub fn checked_add_elapsed(self, elapsed: Duration) -> Result<Self, Error> {
        let micros = i64::try_from(elapsed.as_micros()).map_err(|_| INSTANT_RANGE)?;
        let at = self.micros_since_unix_epoch.checked_add(micros);
        at.map(Self::from_unix_micros).ok_or(INSTANT_RANGE)
    }

    /// Whether this deadline has passed at `now`. A deadline bounds the
    /// half-open span `[start, deadline)`, so it has passed at itself.
    pub const fn is_expired_at(self, now: Self) -> bool {
        now.micros_since_unix_epoch >= self.micros_since_unix_epoch
    }

    /// How long remains until this deadline at `now`; zero once
    /// [expired](Timestamp::is_expired_at).
    pub fn remaining_at(self, now: Self) -> Duration {
        if self.is_expired_at(now) {
            return Duration::ZERO;
        }
        let left = self.micros_since_unix_epoch;
        Duration::from_micros(left.abs_diff(now.micros_since_unix_epoch))
    }

    /// The UTC civil date containing this instant.
    pub fn utc_date(self) -> CivilDate {
        let days = self.micros_since_unix_epoch.div_euclid(MICROS_PER_DAY);
        // |i64::MAX / MICROS_PER_DAY| < i32::MAX, so the day always fits and
        // the saturating fallback is never taken.
        CivilDate {
            days_from_unix_epoch: i32::try_from(days).unwrap_or(if days < 0 {
                i32::MIN
            } else {
                i32::MAX
            }),
        }
    }
}

/// `duration` in microseconds, a positive fraction of one rounded up. A
/// `Duration` holds under 2^85 microseconds, so this fits and the
/// caller's `i64` instant can move by it in `i128` without overflow.
fn ceil_micros(duration: Duration) -> i128 {
    let fraction = !duration.subsec_nanos().is_multiple_of(NANOS_PER_MICRO);
    let whole = i128::try_from(duration.as_micros()).unwrap_or(i128::MAX >> 1);
    whole + i128::from(fraction)
}

const DAYS_PER_ERA: i64 = 146_097;
const UNIX_EPOCH_FROM_MARCH_0000: i64 = 719_468;

impl CivilDate {
    pub const fn from_days_since_unix_epoch(days: i32) -> Self {
        Self {
            days_from_unix_epoch: days,
        }
    }

    pub const fn days_since_unix_epoch(self) -> i32 {
        self.days_from_unix_epoch
    }

    /// Parses a canonical ISO-8601 civil date (`YYYY-MM-DD`, or expanded signed year).
    pub fn parse_iso(text: &str) -> Result<Self, Error> {
        text.parse()
    }

    /// Shifts this date by `days` on the proleptic Gregorian calendar, failing
    /// closed with `OutOfRange` on overflow.
    pub fn add_days(self, days: i64) -> Result<Self, Error> {
        let shifted = i64::from(self.days_from_unix_epoch)
            .checked_add(days)
            .ok_or(DATE_RANGE)?;
        Ok(Self {
            days_from_unix_epoch: i32::try_from(shifted).map_err(|_| DATE_RANGE)?,
        })
    }

    /// Returns midnight (`00:00:00Z`) at the start of this UTC civil date,
    /// failing closed with `OutOfRange` when outside the `i64` microsecond range.
    pub fn start_of_day_utc(&self) -> Result<Timestamp, Error> {
        let micros = i64::from(self.days_from_unix_epoch)
            .checked_mul(MICROS_PER_DAY)
            .ok_or(DATE_RANGE)?;
        Ok(Timestamp {
            micros_since_unix_epoch: micros,
        })
    }

    /// Constructs a date in the proleptic Gregorian calendar, with a year zero.
    pub fn from_ymd(year: i32, month: u8, day: u8) -> Result<Self, Error> {
        let maximum_day = match month {
            2 if is_leap_year(year) => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            _ => return Err(INVALID_DATE),
        };
        if day == 0 || day > maximum_day {
            return Err(INVALID_DATE);
        }

        // The March-based Gregorian eras follow Howard Hinnant's date algorithms.
        // https://howardhinnant.github.io/date_algorithms.html#days_from_civil
        let year = i64::from(year) - i64::from(month <= 2);
        let era = year.div_euclid(400);
        let year_of_era = year.rem_euclid(400);
        let month_from_march = i64::from((month + 9) % 12);
        let day_of_year = (153 * month_from_march + 2) / 5 + i64::from(day) - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        let days = era * DAYS_PER_ERA + day_of_era - UNIX_EPOCH_FROM_MARCH_0000;
        Ok(Self {
            days_from_unix_epoch: i32::try_from(days).map_err(|_| DATE_RANGE)?,
        })
    }

    /// Returns the Gregorian year, month and day, including for pre-epoch dates.
    pub fn to_ymd(self) -> (i32, u8, u8) {
        let days = i64::from(self.days_from_unix_epoch) + UNIX_EPOCH_FROM_MARCH_0000;
        let era = days.div_euclid(DAYS_PER_ERA);
        let day_of_era = days.rem_euclid(DAYS_PER_ERA);
        let year_of_era =
            (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month_from_march = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
        let month = (month_from_march + 2) % 12 + 1;
        let year = year_of_era + era * 400 + i64::from(month <= 2);
        // An `i32` day count spans |year| < 5.9 million, and the March-based
        // arithmetic yields months 1..=12 and days 1..=31, so no fallback is taken.
        (
            i32::try_from(year).unwrap_or(i32::MAX),
            u8::try_from(month).unwrap_or(12),
            u8::try_from(day).unwrap_or(31),
        )
    }
}

fn is_leap_year(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

impl fmt::Display for CivilDate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (year, month, day) = self.to_ymd();
        if (0..=9999).contains(&year) {
            write!(formatter, "{year:04}-{month:02}-{day:02}")
        } else {
            write!(formatter, "{year:+07}-{month:02}-{day:02}")
        }
    }
}

impl FromStr for CivilDate {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        let (year_month, day) = text.rsplit_once('-').ok_or(INVALID_DATE)?;
        let (year, month) = year_month.rsplit_once('-').ok_or(INVALID_DATE)?;
        let signed = year.starts_with(['+', '-']);
        let digits = if signed { &year[1..] } else { year };
        if (signed && digits.len() < 6)
            || (!signed && digits.len() != 4)
            || !digits.bytes().all(|byte| byte.is_ascii_digit())
        {
            return Err(INVALID_DATE);
        }
        let month = two_digits(month).ok_or(INVALID_DATE)?;
        let day = two_digits(day).ok_or(INVALID_DATE)?;
        let year = year.parse::<i32>().map_err(|_| DATE_RANGE)?;
        if signed && (0..=9999).contains(&year) {
            return Err(INVALID_DATE);
        }
        Self::from_ymd(year, month, day)
    }
}

fn two_digits(text: &str) -> Option<u8> {
    match text.as_bytes() {
        [first @ b'0'..=b'9', second @ b'0'..=b'9'] => Some((first - b'0') * 10 + second - b'0'),
        _ => None,
    }
}
