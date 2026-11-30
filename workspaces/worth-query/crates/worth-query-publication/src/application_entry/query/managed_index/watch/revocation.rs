//! Current authority loss retires a managed watch before any further delivery.
use super::*;
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationQueryAdmissionDenialKind as Admission,
    WorthQueryManagedIndexDenialCause as Index,
    WorthQueryOperationAuthorizationDenialKind as Authorization,
    WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal,
    WorthQueryPrincipalResolutionDenialKind as Principal,
    WorthQueryPrincipalResolutionRefusalKind as PrincipalRefusal,
};

pub(super) fn cancel_if_revoked<S, I, T>(
    watch: &mut WorthQueryManagedIndexWatch<S, I>,
    outcome: Result<T, WorthQueryApplicationRequestQueryDenial>,
) -> Result<T, WorthQueryApplicationRequestQueryDenial>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
{
    if outcome.as_ref().is_err_and(revoked) {
        watch
            .cancel()
            .map_err(WorthQueryApplicationRequestQueryDenial::ManagedIndex)?;
    }
    outcome
}

fn revoked(denial: &WorthQueryApplicationRequestQueryDenial) -> bool {
    use WorthQueryApplicationRequestQueryDenial as Denial;
    match denial {
        Denial::PrincipalResolution(cause) => principal_revoked(cause.kind()),
        Denial::Admission(cause) => admission_revoked(cause.kind()),
        Denial::CapabilityAdmission(cause) => authorization_revoked(cause.kind()),
        Denial::ManagedIndex(cause) => match cause.cause() {
            Index::Principal(cause) => principal_revoked(cause.kind()),
            Index::QueryAdmission(cause) => admission_revoked(cause.kind()),
            Index::QueryRead(cause) => cause
                .authorization_denial()
                .is_some_and(|cause| authorization_revoked(cause.kind())),
            _ => false,
        },
        _ => false,
    }
}

fn principal_revoked(kind: Principal) -> bool {
    matches!(
        kind,
        Principal::Refused(
            PrincipalRefusal::DisabledPrincipal
                | PrincipalRefusal::OutsideForkCeiling
                | PrincipalRefusal::ConfinedPrincipal
                | PrincipalRefusal::UnknownPrincipal
                | PrincipalRefusal::StalePrincipalProof
        )
    )
}

fn admission_revoked(kind: Admission) -> bool {
    match kind {
        Admission::StalePrincipal | Admission::StaleScope => true,
        Admission::Authorization(kind) => authorization_revoked(kind),
        _ => false,
    }
}

fn authorization_revoked(kind: Authorization) -> bool {
    matches!(
        kind,
        Authorization::Refused(
            AuthorizationRefusal::StalePrincipal
                | AuthorizationRefusal::StaleScope
                | AuthorizationRefusal::ForkCeiling
                | AuthorizationRefusal::CapabilityGrantMissing
                | AuthorizationRefusal::CapabilityExpired
                | AuthorizationRefusal::ElevationInactive
                | AuthorizationRefusal::ElevationExpired
                | AuthorizationRefusal::ExplicitDenyRuleMatched
        )
    )
}
