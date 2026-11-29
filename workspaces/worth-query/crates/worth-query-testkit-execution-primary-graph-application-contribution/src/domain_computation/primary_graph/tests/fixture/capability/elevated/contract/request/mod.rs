use worth_query_declaration::facade::application_capability::ApplicationCapabilityContract;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityContractBuilder;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityElevationRule;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_declaration::facade::application_schema::ApplicationSchemaDeclarationBuilder;

use crate::domain_computation::primary_graph::tests::fixture::capability::declaration::CapabilityAction;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::contract::command_composition;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::contract::command_constraints;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::contract::command_target;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::contract::delegation;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityElevation;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityElevationGrant;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityElevationIdentity;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityElevationRequester;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityElevationReview;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityElevationStatusField;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityGrant;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityReview;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityReviewKindField;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityReviewResource;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityReviewStatusField;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::RequestCapabilityElevationOperation;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::RequestElevationCapability;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::RequestElevationInput;
use crate::domain_computation::primary_graph::tests::fixture::IdentityExecutionSchema;

pub fn install(
    schema: ApplicationSchemaDeclarationBuilder<IdentityExecutionSchema>,
) -> ApplicationSchemaDeclarationBuilder<IdentityExecutionSchema> {
    schema
        .operation_projection_work_budget(RequestCapabilityElevationOperation::reference(), 32)
        .operation_read_field(
            RequestCapabilityElevationOperation::reference(),
            select_field::<_, _, _, String, _, _>(crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords, crate::domain_computation::primary_graph::tests::fixture::Account, crate::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountLabel"),
        )
        .operation_create(
            RequestCapabilityElevationOperation::reference(),
            CapabilityElevation::reference(),
        )
        .operation_create(
            RequestCapabilityElevationOperation::reference(),
            CapabilityReview::reference(),
        )
        .operation_write(
            RequestCapabilityElevationOperation::reference(),
            select_field::<_, _, _, <CapabilityElevationIdentity as RecordSelection>::Value, _, _>(crate::domain_computation::primary_graph::tests::fixture::ElevationRecords, CapabilityElevation, crate::domain_computation::primary_graph::tests::fixture::CapabilityElevationFacts, "CapabilityElevationIdentity"),
        )
        .operation_write(
            RequestCapabilityElevationOperation::reference(),
            select_field::<_, _, _, String, _, _>(crate::domain_computation::primary_graph::tests::fixture::ElevationRecords, CapabilityElevation, crate::domain_computation::primary_graph::tests::fixture::CapabilityElevationFacts, "CapabilityElevationReason"),
        )
        .operation_write(
            RequestCapabilityElevationOperation::reference(),
            select_field::<_, _, _, <CapabilityElevationStatusField as RecordSelection>::Value, _, _>(crate::domain_computation::primary_graph::tests::fixture::ElevationRecords, CapabilityElevation, crate::domain_computation::primary_graph::tests::fixture::CapabilityElevationFacts, "CapabilityElevationStatusField"),
        )
        .operation_write(
            RequestCapabilityElevationOperation::reference(),
            select_field::<_, _, _, u64, _, _>(crate::domain_computation::primary_graph::tests::fixture::ElevationRecords, CapabilityElevation, crate::domain_computation::primary_graph::tests::fixture::CapabilityElevationFacts, "CapabilityElevationNotBefore"),
        )
        .operation_write(
            RequestCapabilityElevationOperation::reference(),
            select_field::<_, _, _, u64, _, _>(crate::domain_computation::primary_graph::tests::fixture::ElevationRecords, CapabilityElevation, crate::domain_computation::primary_graph::tests::fixture::CapabilityElevationFacts, "CapabilityElevationNotAfter"),
        )
        .operation_write(
            RequestCapabilityElevationOperation::reference(),
            select_field::<_, _, _, String, _, _>(crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords, CapabilityReview, crate::domain_computation::primary_graph::tests::fixture::CapabilityReviewFacts, "CapabilityReviewIdentity"),
        )
        .operation_write(
            RequestCapabilityElevationOperation::reference(),
            select_field::<_, _, _, <CapabilityReviewKindField as RecordSelection>::Value, _, _>(crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords, CapabilityReview, crate::domain_computation::primary_graph::tests::fixture::CapabilityReviewFacts, "CapabilityReviewKindField"),
        )
        .operation_write(
            RequestCapabilityElevationOperation::reference(),
            select_field::<_, _, _, <CapabilityReviewStatusField as RecordSelection>::Value, _, _>(crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords, CapabilityReview, crate::domain_computation::primary_graph::tests::fixture::CapabilityReviewFacts, "CapabilityReviewStatusField"),
        )
        .operation_link(
            RequestCapabilityElevationOperation::reference(),
            CapabilityElevationRequester::reference(),
        )
        .operation_link(
            RequestCapabilityElevationOperation::reference(),
            CapabilityElevationGrant::reference(),
        )
        .operation_link(
            RequestCapabilityElevationOperation::reference(),
            CapabilityElevationReview::reference(),
        )
        .operation_link(
            RequestCapabilityElevationOperation::reference(),
            CapabilityReviewResource::reference(),
        )
        .capability(request_contract())
}

pub fn request_contract() -> ApplicationCapabilityContract<
    IdentityExecutionSchema,
    RequestElevationCapability,
    RequestCapabilityElevationOperation,
    RequestElevationInput,
> {
    ApplicationCapabilityContractBuilder::new(
        RequestElevationCapability::reference(),
        RequestCapabilityElevationOperation::reference(),
        CapabilityGrant::reference(),
    )
    .target(command_target(CapabilityAction::RequestElevation))
    .constraints(command_constraints())
    .delegation(delegation())
    .composition(command_composition())
    .elevation(ApplicationCapabilityElevationRule::not_applicable())
    .build()
}
