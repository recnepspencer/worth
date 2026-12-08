//! A time zone or fixed offset is a capability calendar: local-date grant
//! validity is the local civil date of the one admission instant.
use worth_foundational::facade::{CanonicalDate, CanonicalTimestamp};
use worth_query_execution::facade::primary_graph::{
    WorthQueryCapabilityCalendar, WorthQueryCapabilityCalendarDenial,
};

use super::{
    WorthQueryLocalCalendarDenial, WorthQueryTimeZone, WorthQueryUtcOffset, ZoneRules,
    MICROS_PER_SECOND,
};

impl WorthQueryCapabilityCalendar for WorthQueryTimeZone {
    fn local_date(
        &self,
        instant: CanonicalTimestamp,
    ) -> Result<CanonicalDate, WorthQueryCapabilityCalendarDenial> {
        self.date_at(instant).map_err(Into::into)
    }

    fn exclusive_date_boundary(&self, instant: CanonicalTimestamp) -> Option<CanonicalTimestamp> {
        let midnight = self.offset_at(instant).exclusive_date_boundary(instant)?;
        let second = instant
            .micros_since_unix_epoch
            .div_euclid(MICROS_PER_SECOND);
        let transition = match &self.rules {
            ZoneRules::Fixed(_) => None,
            ZoneRules::Tzif(rules) => rules.next_boundary(second),
            ZoneRules::Posix(rule) => rule.next_boundary(second),
        };
        let boundary = transition
            .and_then(|second| second.checked_mul(MICROS_PER_SECOND))
            .map_or(midnight.micros_since_unix_epoch, |transition| {
                transition.min(midnight.micros_since_unix_epoch)
            });
        Some(CanonicalTimestamp {
            micros_since_unix_epoch: boundary,
        })
    }
}

impl WorthQueryCapabilityCalendar for WorthQueryUtcOffset {
    fn local_date(
        &self,
        instant: CanonicalTimestamp,
    ) -> Result<CanonicalDate, WorthQueryCapabilityCalendarDenial> {
        self.date_at(instant).map_err(Into::into)
    }

    fn exclusive_date_boundary(&self, instant: CanonicalTimestamp) -> Option<CanonicalTimestamp> {
        let day = i64::from(self.date_at(instant).ok()?.days_from_unix_epoch);
        let midnight =
            ((day + 1) * 86_400 - i64::from(self.seconds_east())).checked_mul(MICROS_PER_SECOND)?;
        Some(CanonicalTimestamp {
            micros_since_unix_epoch: midnight,
        })
    }
}

impl From<WorthQueryLocalCalendarDenial> for WorthQueryCapabilityCalendarDenial {
    fn from(cause: WorthQueryLocalCalendarDenial) -> Self {
        use WorthQueryLocalCalendarDenial as Cause;
        match cause {
            Cause::OffsetOutOfRange => Self::OffsetOutOfRange,
            Cause::InstantOutOfRange => Self::InstantOutOfRange,
            Cause::MalformedZone => Self::MalformedZone,
            Cause::SystemZoneUnreadable(kind) => Self::SystemZoneUnreadable(kind),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_calendar_boundary_is_the_first_instant_on_the_next_day() {
        let zone = WorthQueryTimeZone::fixed(WorthQueryUtcOffset::from_hours_east(-7).unwrap());
        let midnight = CanonicalTimestamp {
            micros_since_unix_epoch: 7 * 3_600_000_000,
        };
        let before = CanonicalTimestamp {
            micros_since_unix_epoch: midnight.micros_since_unix_epoch - 1,
        };
        assert_eq!(zone.exclusive_date_boundary(before), Some(midnight));
        assert_ne!(zone.local_date(before), zone.local_date(midnight));
    }

    #[test]
    fn a_posix_transition_caps_the_current_offset_window() {
        let zone = WorthQueryTimeZone::from_tz_variable("MST7MDT,M3.2.0,M11.1.0").unwrap();
        let now = CanonicalTimestamp::from_ymd_hms_micros(2026, 3, 8, 8, 0, 0, 0).unwrap();
        let transition = CanonicalTimestamp::from_ymd_hms_micros(2026, 3, 8, 9, 0, 0, 0).unwrap();
        assert_eq!(zone.exclusive_date_boundary(now), Some(transition));
    }
}
