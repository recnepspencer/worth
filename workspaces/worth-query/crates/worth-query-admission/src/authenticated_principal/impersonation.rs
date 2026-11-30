//! Acting as another principal inside one sandbox.
//!
//! The result keeps the impersonator's own authentication and expiry. Request
//! admission refuses it on every branch outside the environment it names, and
//! inside one whose policy does not allow impersonation.

use worth_foundational::facade::HomeIncarnationDomain;
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity;

use super::WorthQueryAuthenticatedExternalPrincipal;

/// `impersonator`, acting as `identity` inside `environment`.
pub fn impersonate_in_environment<Schema>(
    impersonator: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
    identity: WorthQueryExternalPrincipalIdentity,
    environment: HomeIncarnationDomain,
) -> WorthQueryAuthenticatedExternalPrincipal<Schema> {
    impersonator.confined_to(identity, environment)
}
