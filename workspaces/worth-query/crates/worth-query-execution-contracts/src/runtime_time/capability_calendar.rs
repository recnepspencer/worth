//! The civil calendar local-date grant validity is read on.
//!
//! A calendar is part of a Home's trusted time basis, beside its time source:
//! the host chooses it once while opening, and operation callers cannot
//! supply or replace it. It is a pure mapping from the one admission instant
//! to a local date; it never reads the operating system's zone or clock.

use worth_foundational::facade::{CanonicalDate, CanonicalTimestamp};

/// The calendar could not name the local date of an instant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryCapabilityCalendarDenial {
    OffsetOutOfRange,
    InstantOutOfRange,
    MalformedZone,
    SystemZoneUnreadable(std::io::ErrorKind),
}

/// Maps a trusted UTC instant to the local civil date it falls on.
pub trait WorthQueryCapabilityCalendar: Send + Sync + 'static {
    fn local_date(
        &self,
        instant: CanonicalTimestamp,
    ) -> Result<CanonicalDate, WorthQueryCapabilityCalendarDenial>;

    /// An exclusive upper bound on retaining the local date of `instant`.
    /// Every instant in `[instant, bound)` must have the same local date.
    /// The default requires a fresh calendar decision for each admission.
    fn exclusive_date_boundary(&self, _instant: CanonicalTimestamp) -> Option<CanonicalTimestamp> {
        None
    }
}

impl<Calendar> WorthQueryCapabilityCalendar for Calendar
where
    Calendar: Fn(CanonicalTimestamp) -> Result<CanonicalDate, WorthQueryCapabilityCalendarDenial>
        + Send
        + Sync
        + 'static,
{
    fn local_date(
        &self,
        instant: CanonicalTimestamp,
    ) -> Result<CanonicalDate, WorthQueryCapabilityCalendarDenial> {
        self(instant)
    }
}

worth_query_admission::query_denial_report!(WorthQueryCapabilityCalendarDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::OffsetOutOfRange => description!(
            "query.contracts.capability_calendar.offset_out_of_range",
            Exhausted,
            "Capability calendar: offset out of range.",
        ),
        Self::InstantOutOfRange => description!(
            "query.contracts.capability_calendar.instant_out_of_range",
            Exhausted,
            "Capability calendar: instant out of range.",
        ),
        Self::MalformedZone => description!(
            "query.contracts.capability_calendar.malformed_zone",
            InvalidInput,
            "Capability calendar: malformed zone.",
        ),
        Self::SystemZoneUnreadable(..) => description!(
            "query.contracts.capability_calendar.system_zone_unreadable",
            Unavailable,
            "Capability calendar: system zone unreadable.",
        ),
    }
});

impl std::error::Error for WorthQueryCapabilityCalendarDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
