//! One Query-owner preparation for the exact freshly resolved source access.

use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_declaration::facade::application_query::ApplicationQueryBinding;
use worth_query_declaration::facade::application_query::ApplicationQueryScopeBinding;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_declaration::facade::application_schema::ApplicationStructuredValueBinding;
use worth_query_installation::facade::WorthQueryInstalledApplicationQueryBinding;

use super::*;
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationQueryControls;
use crate::domain_computation::primary_graph::WorthQueryEntityResolutionDenial;
use crate::domain_computation::primary_graph::WorthQueryObservedSource;
use crate::domain_computation::primary_graph::WorthQueryPrincipalResolutionMode;
use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionDenial;

mod access;

type Parameters<Schema, Binding> =
    <<Binding as ApplicationQueryBinding<Schema>>::ParameterBinding as ApplicationStructuredValueBinding>::Value;
type ResultValue<Schema, Binding> =
    <<Binding as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value;
type Scope<Schema, Binding> =
    <<Binding as ApplicationQueryBinding<Schema>>::ScopeBinding as ApplicationQueryScopeBinding<
        Schema,
    >>::Scope;

/// The terminal Query permission result retains original owner stops. A
/// caller cannot substitute a stale principal or scope into the read plan.
pub enum FreshQueryPermissionStop<E> {
    Principal(WorthQueryPrincipalResolutionDenial),
    Scope(WorthQueryEntityResolutionDenial),
    Query(WorthQueryApplicationQueryAdmissionDenial),
    Inspect(E),
}

impl<E> FreshQueryPermissionStop<E> {
    /// Project each original owner denial into the caller's terminal contract.
    pub fn into_denial(
        self,
        principal: impl FnOnce(WorthQueryPrincipalResolutionDenial) -> E,
        scope: impl FnOnce(WorthQueryEntityResolutionDenial) -> E,
        query: impl FnOnce(WorthQueryApplicationQueryAdmissionDenial) -> E,
    ) -> E {
        match self {
            Self::Principal(cause) => principal(cause),
            Self::Scope(cause) => scope(cause),
            Self::Query(cause) => query(cause),
            Self::Inspect(cause) => cause,
        }
    }
}

mod coordination;
