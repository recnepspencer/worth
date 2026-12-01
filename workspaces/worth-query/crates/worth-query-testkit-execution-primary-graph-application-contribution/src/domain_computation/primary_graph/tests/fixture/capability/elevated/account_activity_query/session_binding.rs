//! Typed Home request for the fixture's protected activity query.

use super::*;
use crate::domain_computation::primary_graph::tests::fixture;
use fixture::IdentityExecutionSchema as Schema;
use worth_query_declaration::facade::{
    application_query::{
        ApplicationQueryBinding, ApplicationQueryBindingLimits, ApplicationQueryFieldScope,
        ApplicationQueryIntent,
    },
    application_schema::{ApplicationPrincipalBindingRef, U64ApplicationValueBinding},
};

#[derive(Clone)]
pub struct ElevatedRead;

worth_query_declaration::worth_query_structured_value_binding!(
    pub ElevatedReadInput for ElevatedRead { identity: "worth.query.court.elevated_read.v1" }
);

pub struct ElevatedReadBinding;

impl ApplicationQueryBinding<Schema> for ElevatedReadBinding {
    type Input = ElevatedRead;
    type InputBinding = ElevatedReadInput;
    type Query = ElevatedAccountActivityQuery;
    type ParameterBinding = ElevatedAccountActivityQueryParametersBinding;
    type ResultBinding = ElevatedAccountActivityQueryResultBinding;
    type ScopeBinding = ApplicationQueryFieldScope<fixture::AccountIdentity>;
    type PrincipalBinding = fixture::IdentityBinding;
    type Mapping = fixture::ExternalMapping;
    type Principal = fixture::Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;

    const IDENTITY: &'static str = "worth.query.court.elevated_read.binding.v1";
    const LIMITS: ApplicationQueryBindingLimits = ApplicationQueryBindingLimits::results(1);

    fn scope_field() -> fixture::AccountIdentity {
        account_field()
    }

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        Schema,
        Self::PrincipalBinding,
        Self::Mapping,
        Self::Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        fixture::IdentityBinding::reference()
    }
}

impl ApplicationQueryIntent<Schema> for ElevatedRead {
    type Binding = ElevatedReadBinding;

    fn parameters(&self) -> ApplicationQueryParameterSet<ElevatedAccountActivityQuery> {
        elevated_account_activity_parameters("account-1")
    }

    fn into_scope(self) -> ApplicationQueryFieldScope<fixture::AccountIdentity> {
        ApplicationQueryFieldScope::new(account_field(), "account-1".to_owned())
    }
}

pub fn account_field() -> fixture::AccountIdentity {
    select_field::<_, _, _, String, _, _>(
        fixture::ExecutionRecords,
        fixture::Account,
        fixture::AccountPolicy,
        "AccountIdentity",
    )
}
