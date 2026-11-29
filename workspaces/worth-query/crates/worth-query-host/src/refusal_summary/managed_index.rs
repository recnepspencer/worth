//! Managed-index refusals: watch close, rebuild and readiness.
use worth_query_execution::facade::primary_graph::{
    WorthQueryManagedIndexDenial, WorthQueryManagedIndexDenialCause as Cause,
    WorthQueryManagedIndexRefusal as Refusal,
};

use super::live_open::live_open;
use super::request::{BUSY, CAPACITY, INTERNAL, STALE, STORAGE, VERSION_MISMATCH};
use super::stops::{native, principal_resolution, work};
use super::summary::{
    WorthQueryRefusalCategory as Category, WorthQueryRefusalSummary as Summary,
    WorthQueryUserFacingRefusal,
};

const INDEX_PREPARING: Summary = Summary::with_message(
    Category::Unavailable,
    "Search is still being prepared. Try again in a moment.",
);
const INDEX_CLOSED: Summary = Summary::with_message(
    Category::Unavailable,
    "This search was closed. Reopen it to keep watching for changes.",
);

impl WorthQueryUserFacingRefusal for WorthQueryManagedIndexDenial {
    fn user_summary(&self) -> Summary {
        match self.cause() {
            Cause::Refused(refusal) => refused(refusal),
            Cause::Execution(cause) => native(cause),
            Cause::Request(cause) => work(&cause),
            Cause::Interrupted(_) => return Summary::from_denial(self),
            Cause::Scope(cause) => cause.user_summary(),
            Cause::QueryAdmission(cause) => cause.user_summary(),
            Cause::QueryRead(cause) => cause.user_summary(),
            Cause::LiveAdmission(cause) => live_open(cause),
            Cause::Principal(denial) => principal_resolution(denial.kind()),
            Cause::SourceVerification { .. } | Cause::Source(_) => STALE,
            Cause::CurrentControl(_) | Cause::Product(_) | Cause::NativeAdmission(_) => BUSY,
            Cause::GraphWork(_) => CAPACITY,
            Cause::Work(_) | Cause::NativeSource(_) => STORAGE,
            Cause::Installation(_) => INTERNAL,
        }
        .with_report(self)
    }
}

fn refused(refusal: Refusal) -> Summary {
    match refusal {
        Refusal::BuildInProgress
        | Refusal::NotReady
        | Refusal::StaleImage
        | Refusal::RootUnavailable
        | Refusal::SnapshotUnavailable => INDEX_PREPARING,
        Refusal::Disposed => INDEX_CLOSED,
        Refusal::IndexNotInstalled(_) => VERSION_MISMATCH,
        Refusal::InstallationAccountingOverflow | Refusal::CapacityAccountingOverflow => CAPACITY,
        _ if worth_execution::report::Reportable::denial_class(&refusal)
            == worth_execution::report::DenialClass::Exhausted =>
        {
            return Summary::from_denial(&refusal)
        }
        _ => INTERNAL,
    }
}
