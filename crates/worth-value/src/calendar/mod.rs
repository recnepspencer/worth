//! The local civil date of an instant under a fixed offset or a time zone's
//! rules (RFC 8536 TZif, POSIX `TZ` rules, or the Windows registry zone).
//!
//! The operating system's zone is read only at [`TimeZone::load_system`]; the
//! current instant comes from a [`crate::Clock`], never from the OS directly.

mod posix_rule;
mod system_zone;
mod tzif;
mod windows_zone;

use crate::{CivilDate, Clock, Error, Timestamp};

type Denial = Error;

const MICROS_PER_SECOND: i64 = 1_000_000;
/// RFC 8536 bounds a local time type's offset to `-89999..=93599` seconds.
const OFFSET_SECONDS: std::ops::RangeInclusive<i32> = -89_999..=93_599;

/// A UTC offset in seconds east of Greenwich (UTC-7 is `-25_200`).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct UtcOffset {
    seconds_east: i32,
}

impl UtcOffset {
    pub const UTC: Self = Self { seconds_east: 0 };

    pub fn from_seconds_east(seconds_east: i32) -> Result<Self, Error> {
        OFFSET_SECONDS
            .contains(&seconds_east)
            .then_some(Self { seconds_east })
            .ok_or(Error::OutOfRange { what: "UTC offset" })
    }

    /// A whole-hour offset east of UTC (`-7` is UTC-7).
    pub fn from_hours_east(hours: i8) -> Result<Self, Error> {
        Self::from_seconds_east(i32::from(hours) * 3_600)
    }

    pub const fn seconds_east(self) -> i32 {
        self.seconds_east
    }

    /// The local civil date of `instant` at this offset.
    pub fn date_at(self, instant: Timestamp) -> Result<CivilDate, Error> {
        let shifted = instant
            .unix_micros()
            .checked_add(i64::from(self.seconds_east) * MICROS_PER_SECOND)
            .ok_or(Error::OutOfRange {
                what: "local instant",
            })?;
        Ok(Timestamp::from_unix_micros(shifted).utc_date())
    }
}

/// Time zone rules: a fixed offset, TZif transitions with their trailing
/// rule, or a POSIX `TZ` rule.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TimeZone {
    rules: ZoneRules,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum ZoneRules {
    Fixed(UtcOffset),
    Tzif(tzif::TzifRules),
    Posix(posix_rule::PosixRule),
}

impl TimeZone {
    pub const UTC: Self = Self::fixed(UtcOffset::UTC);

    pub const fn fixed(offset: UtcOffset) -> Self {
        Self {
            rules: ZoneRules::Fixed(offset),
        }
    }

    /// Parses TZif zone bytes (versions 1 to 4), such as a file under
    /// `/usr/share/zoneinfo`.
    pub fn from_tzif(bytes: &[u8]) -> Result<Self, Error> {
        tzif::TzifRules::parse(bytes).map(|rules| Self {
            rules: ZoneRules::Tzif(rules),
        })
    }

    /// Parses a POSIX `TZ` rule such as `MST7MDT,M3.2.0,M11.1.0`.
    pub fn from_posix_rule(rule: &str) -> Result<Self, Error> {
        posix_rule::PosixRule::parse(rule).map(Self::posix)
    }

    /// Reads the operating system's zone (the `TZ` variable, else the
    /// platform default). File or registry I/O: load once and keep it.
    pub fn load_system() -> Result<Self, Error> {
        system_zone::load()
    }

    /// Resolves a `TZ` environment value; `None` is the platform default,
    /// which is refused when missing rather than replaced by UTC.
    pub fn from_tz_environment(value: Option<&str>) -> Result<Self, Error> {
        system_zone::from_environment(value)
    }

    /// Resolves a `TZ`-format value as `tzset(3)` does: empty is UTC, `:`
    /// is the platform default, `:name` is a zone file or database name,
    /// and a bare value is a zone name, else a POSIX rule.
    pub fn from_tz_variable(value: &str) -> Result<Self, Error> {
        system_zone::from_variable(value)
    }

    /// Parses `reg query HKLM\SYSTEM\CurrentControlSet\Control\TimeZoneInformation`
    /// output into a yearly rule, or a fixed offset without daylight time.
    pub fn from_windows_registry_query(export: &str) -> Result<Self, Error> {
        windows_zone::from_registry_query(export)
    }

    /// The UTC offset in effect at `instant`.
    pub fn offset_at(&self, instant: Timestamp) -> UtcOffset {
        let seconds = instant.unix_micros().div_euclid(MICROS_PER_SECOND);
        match &self.rules {
            ZoneRules::Fixed(offset) => *offset,
            ZoneRules::Tzif(rules) => rules.offset_at(seconds),
            ZoneRules::Posix(rule) => rule.offset_at(seconds),
        }
    }

    /// The local civil date of `instant` in this zone.
    pub fn date_at(&self, instant: Timestamp) -> Result<CivilDate, Error> {
        self.offset_at(instant).date_at(instant)
    }

    /// Today's local civil date by `clock`.
    pub fn today(&self, clock: &dyn Clock) -> Result<CivilDate, Error> {
        self.date_at(clock.wall()?)
    }

    fn posix(rule: posix_rule::PosixRule) -> Self {
        Self {
            rules: ZoneRules::Posix(rule),
        }
    }
}
