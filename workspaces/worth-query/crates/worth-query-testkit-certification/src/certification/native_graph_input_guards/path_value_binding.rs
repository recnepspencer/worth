//! Normal query-source mutation binding, with no effect callback or arithmetic.
pub use super::{
    actions::{DenialBinding, ResultBinding},
    path_value::{Bump, BumpInput, BumpRow},
    revision_query,
    schema::*,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_decl::facade::{application_operation::*, application_schema::*};
pub use worth_query_host::facade::primary_graph::{
    WorthQueryOperationBodyDecision, WorthQueryOperationBodyDenial,
};
pub struct BumpBinding;
impl ApplicationMutationAdmissionBinding<Schema> for BumpBinding {
    type Admission = ApplicationConventionalAdmission;
}
impl ApplicationMutationBinding<Schema> for BumpBinding {
    type Input = BumpRow;
    type InputBinding = BumpInput;
    type Result = ();
    type ResultBinding = ResultBinding;
    type IdempotencyKey = u64;
    type Operation = Bump;
    type Decision = WorthQueryOperationBodyDecision<Schema, Row>;
    type Denial = WorthQueryOperationBodyDenial;
    type DenialBinding = DenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = ApplicationMutationFieldScope<RowIdentity>;
    type PrincipalBinding = PrincipalBinding;
    type Mapping = Mapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = ApplicationQueryMutationSource<revision_query::Query>;
    const IDENTITY: &'static str = "worth.query.path-value.binding.v1";
    const HANDLER_IDENTITY: &'static str = "worth.query.path-value.body.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "worth.query.path-value.request.v1";
    const WORKFLOW_POSTURE: worth_query_decl::facade::application_operation::WorkflowPosture<
        Schema,
    > = worth_query_decl::facade::application_operation::WorkflowPosture::Program;
    fn scope_field() -> RowIdentity {
        select_field::<_, _, _, String, _, _>(InputModel, Row, RowFacts, "RowIdentity")
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        Schema,
        PrincipalBinding,
        Mapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        PrincipalBinding::reference()
    }
}
impl ApplicationMutationIntent<Schema> for BumpRow {
    type Binding = BumpBinding;
    fn input(&self) -> &Self {
        self
    }
    fn scope_binding(&self) -> <BumpBinding as ApplicationMutationBinding<Schema>>::ScopeBinding {
        ApplicationMutationFieldScope::new(
            select_field::<_, _, _, String, _, _>(InputModel, Row, RowFacts, "RowIdentity"),
            self.row.clone(),
        )
    }
}
