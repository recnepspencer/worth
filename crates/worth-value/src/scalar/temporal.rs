//! Civil dates and UTC instants on the proleptic Gregorian calendar.
use std::{fmt, str::FromStr};

use crate::Error;

const MICROS_PER_DAY: i64 = 86_400_000_000;
const INVALID_DATE: Error = Error::InvalidText { what: "civil date" };
const DATE_RANGE: Error = Error::OutOfRange { what: "civil date" };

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
    pub const fn from_unix_micros(micros: i64) -> Self {
        Self {
            micros_since_unix_epoch: micros,
        }
    }

    pub const fn unix_micros(self) -> i64 {
        self.micros_since_unix_epoch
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
