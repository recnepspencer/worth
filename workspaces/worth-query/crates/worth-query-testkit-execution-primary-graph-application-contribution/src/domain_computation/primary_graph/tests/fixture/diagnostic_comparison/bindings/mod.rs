//! Ordinary installed bindings retain each actual query and scope meaning.
use crate::domain_computation::primary_graph::tests::fixture::diagnostic_comparison::*;
use crate::domain_computation::primary_graph::tests::fixture::ExternalMapping;
use crate::domain_computation::primary_graph::tests::fixture::IdentityBinding;
use crate::domain_computation::primary_graph::tests::fixture::Principal;
use worth_query_declaration::facade::application_query::ApplicationQueryBinding;
use worth_query_declaration::facade::application_query::ApplicationQueryBindingLimits;
use worth_query_declaration::facade::application_query::ApplicationQueryFieldScope;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_declaration::facade::application_schema::U64ApplicationValueBinding;

macro_rules! binding {
    ($binding:ident, $query:ty, $identity:literal) => {
        pub struct $binding;
        impl ApplicationQueryBinding<IdentityExecutionSchema> for $binding {
            type Input = AccountSummaryParameters;
            type InputBinding = DiagnosticParametersBinding;
            type Query = $query;
            type ParameterBinding = DiagnosticParametersBinding;
            type ResultBinding = DiagnosticResultBinding;
            type ScopeBinding = ApplicationQueryFieldScope<AccountStatus>;
            type PrincipalBinding = IdentityBinding;
            type Mapping = ExternalMapping;
            type Principal = Principal;
            type PrincipalIdentity = u64;
            type PrincipalIdentityBinding = U64ApplicationValueBinding;
            const IDENTITY: &'static str = $identity;
            const LIMITS: ApplicationQueryBindingLimits = ApplicationQueryBindingLimits::results(4);
            fn scope_field() -> AccountStatus {
                select_field::<_, _, _, String, _, _>(crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords, Account, crate::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus")
            }
            fn principal_binding() -> worth_query_declaration::facade::application_schema::ApplicationPrincipalBindingRef<
                IdentityExecutionSchema, IdentityBinding, ExternalMapping, Principal, u64, U64ApplicationValueBinding> {
                IdentityBinding::reference()
            }
        }
    };
}
binding!(
    DiagnosticAccountBinding,
    DiagnosticAccountQuery,
    "worth.query.test.diagnostic-account.v1"
);
binding!(
    GovernedDiagnosticAccountBinding,
    DiagnosticAccountQuery,
    "worth.query.test.diagnostic-account-governed.v1"
);
binding!(
    DeniedDiagnosticInternalBinding,
    DeniedDiagnosticInternalQuery,
    "worth.query.test.diagnostic-internal-denied.v1"
);
binding!(
    DeniedDiagnosticRelationBinding,
    DeniedDiagnosticRelationQuery,
    "worth.query.test.diagnostic-relation-denied.v1"
);
binding!(
    DeniedDiagnosticFieldBinding,
    DeniedDiagnosticFieldQuery,
    "worth.query.test.diagnostic-field-denied.v1"
);
