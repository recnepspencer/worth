//! A conventional review operation on the shared review kind.

use super as fixture;
use super::{
    capability::elevated::{CapabilityReviewKind, CapabilityReviewStatus},
    Account, AccountIdentity, AccountPolicy, CapabilityReview, CapabilityReviewFacts,
    CapabilityReviewResource, ExecutionRecords, IdentityExecutionSchema as Schema,
};
use worth_query_declaration::facade::{
    application_operation::*,
    application_schema::{fragment::select_field, *},
};
use worth_query_declaration::{
    worth_query_operation, worth_query_operation_creates, worth_query_operation_links,
    worth_query_operation_reads, worth_query_structured_value_binding,
};
use worth_query_execution::facade::primary_graph::WorthQueryInvariantMutationTarget;

pub const REVIEW: &str = "routine-account-review";

worth_query_structured_value_binding!(pub ReviewValue for () { identity: "worth.rust.unit" });
worth_query_operation!(pub RecordRoutineReview for Schema, input ReviewValue);
worth_query_operation_creates!(RecordRoutineReview => [CapabilityReview]);
worth_query_operation_reads!(RecordRoutineReview => [AccountIdentity]);
worth_query_operation_links!(RecordRoutineReview => [CapabilityReviewResource]);
impl OperationRequiresAbility<RecordRoutineReview> for fixture::ViewAccount {}

macro_rules! review_field {
    ($name:literal, $value:ty) => {
        select_field::<_, _, _, $value, _, _>(
            ExecutionRecords,
            CapabilityReview,
            CapabilityReviewFacts,
            $name,
        )
    };
}

impl ApplicationDeclaredOperation<Schema> for RecordRoutineReview {
    fn declare_access(
        schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> ApplicationSchemaDeclarationBuilder<Schema> {
        let operation = Self::reference();
        schema
            .operation_projection_work_budget(operation, 16)
            .operation_requires_ability(operation, fixture::ViewAccount::reference())
            .operation_read_field(operation, RecordReview::scope_field())
            .operation_create(operation, CapabilityReview::reference())
            .operation_write(operation, review_field!("CapabilityReviewIdentity", String))
            .operation_write(
                operation,
                review_field!("CapabilityReviewKindField", CapabilityReviewKind),
            )
            .operation_write(
                operation,
                review_field!("CapabilityReviewStatusField", CapabilityReviewStatus),
            )
            .operation_link(operation, CapabilityReviewResource::reference())
    }
}

pub struct RecordReview;

impl ApplicationMutationBinding<Schema> for RecordReview {
    type Input = ();
    type InputBinding = ReviewValue;
    type Result = ();
    type ResultBinding = ReviewValue;
    type IdempotencyKey = u64;
    type Operation = RecordRoutineReview;
    type Decision = WorthQueryInvariantMutationTarget<Schema, Account>;
    type Denial = ();
    type DenialBinding = ReviewValue;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = ApplicationMutationFieldScope<AccountIdentity>;
    type PrincipalBinding = fixture::IdentityBinding;
    type Mapping = fixture::ExternalMapping;
    type Principal = fixture::Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;
    const IDENTITY: &'static str = "worth.query.court.routine_review";
    const HANDLER_IDENTITY: &'static str = Self::IDENTITY;
    const IDEMPOTENCY_IDENTITY: &'static str = Self::IDENTITY;

    fn scope_field() -> AccountIdentity {
        select_field(ExecutionRecords, Account, AccountPolicy, "AccountIdentity")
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

impl ApplicationMutationAdmissionBinding<Schema> for RecordReview {
    type Admission = ApplicationConventionalAdmission;
}

#[derive(Clone)]
pub struct RoutineReview;

impl ApplicationMutationIntent<Schema> for RoutineReview {
    type Binding = RecordReview;

    fn input(&self) -> &() {
        &()
    }

    fn scope_binding(&self) -> ApplicationMutationFieldScope<AccountIdentity> {
        ApplicationMutationFieldScope::new(RecordReview::scope_field(), "account-1".into())
    }
}
