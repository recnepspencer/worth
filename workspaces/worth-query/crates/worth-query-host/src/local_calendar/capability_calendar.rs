//! A time zone or fixed offset is a capability calendar: local-date grant
//! validity is the local civil date of the one admission instant.
use worth_foundational::facade::{CanonicalDate, CanonicalTimestamp};
use worth_query_execution::facade::primary_graph::{
    WorthQueryCapabilityCalendar, WorthQueryCapabilityCalendarDenial,
};

use super::{WorthQueryLocalCalendarDenial, WorthQueryTimeZone, WorthQueryUtcOffset};

impl WorthQueryCapabilityCalendar for WorthQueryTimeZone {
    fn local_date(
        &self,
        instant: CanonicalTimestamp,
    ) -> Result<CanonicalDate, WorthQueryCapabilityCalendarDenial> {
        self.date_at(instant).map_err(Into::into)
    }
}

impl WorthQueryCapabilityCalendar for WorthQueryUtcOffset {
    fn local_date(
        &self,
        instant: CanonicalTimestamp,
    ) -> Result<CanonicalDate, WorthQueryCapabilityCalendarDenial> {
        self.date_at(instant).map_err(Into::into)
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
