//! Exercise the fixture's exact approved scope through the ordinary Session API.

use super::{fixture, Session};
use fixture::capability::elevated::{
    self,
    account_activity_query::{session_binding::ElevatedRead, ElevatedAccountActivityResult},
};
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationRequestQueryDenial,
    primary_graph::WorthQueryApprovedElevation,
};

pub(super) fn query(
    session: &Session<'_>,
    approved: &WorthQueryApprovedElevation,
) -> Result<Vec<ElevatedAccountActivityResult>, WorthQueryApplicationRequestQueryDenial> {
    session.query_approved(
        ElevatedRead,
        approved,
        elevated::ElevatedTouchAccountCapability::reference(),
        elevated::ElevatedCapabilityTouchOperation::reference(),
        input(),
    )
}

pub(super) fn query_without_approval(
    session: &Session<'_>,
) -> Result<Vec<ElevatedAccountActivityResult>, WorthQueryApplicationRequestQueryDenial> {
    session.query_governed(
        ElevatedRead,
        elevated::ElevatedTouchAccountCapability::reference(),
        elevated::ElevatedCapabilityTouchOperation::reference(),
        input(),
    )
}

fn input() -> elevated::ElevatedCapabilityTouchInput {
    elevated::ElevatedCapabilityTouchInput {
        account: "account-1".to_owned(),
        elevation: Some("elevation-2".to_owned()),
        substitute_resource_selector: false,
        action: fixture::CapabilityAction::Touch,
        purpose: fixture::CapabilityPurpose::AccountMaintenance,
        disclosure: fixture::CapabilityDisclosure::AccountActivity,
        amount: 50,
    }
}
