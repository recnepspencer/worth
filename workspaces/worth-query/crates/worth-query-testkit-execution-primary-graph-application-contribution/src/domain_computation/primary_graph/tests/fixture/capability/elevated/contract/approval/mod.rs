use worth_query_declaration::facade::application_capability::ApplicationCapabilityActorComposition;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityAllowRule;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityComposition;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityConflictRule;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityContract;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityContractBuilder;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityDecisionComposition;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityDenyRule;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityDistinctActorRule;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityElevationRule;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityGraphClause;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityGraphRule;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityPathContextAnchor;
use worth_query_declaration::facade::application_capability::ApplicationCapabilitySeparationOfDutyRule;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_declaration::facade::application_schema::ApplicationAuthorizationPathBuilder;
use worth_query_declaration::facade::application_schema::ApplicationSchemaDeclarationBuilder;

use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::ApproveCapabilityElevationOperation;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::ApproveElevationCapability;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::ApproveElevationInput;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityConflictingBeneficiary;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityElevationApprover;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityElevationGrant;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityElevationIdentity;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityElevationRequester;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityElevationResource;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityElevationReview;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityElevationSlot;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityElevationStatusField;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityGrant;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityGrantor;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityResource;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityReviewKindField;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityReviewResource;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityReviewStatusField;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::CapabilityReviewer;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::contract::command_constraints;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::contract::propagation::command_propagation;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::contract::command_target;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::contract::delegation;
use crate::domain_computation::primary_graph::tests::fixture::Account;
use crate::domain_computation::primary_graph::tests::fixture::capability::declaration::CapabilityAction;
use crate::domain_computation::primary_graph::tests::fixture::IdentityExecutionSchema;
use crate::domain_computation::primary_graph::tests::fixture::Principal;

pub fn install(
    schema: ApplicationSchemaDeclarationBuilder<IdentityExecutionSchema>,
) -> ApplicationSchemaDeclarationBuilder<IdentityExecutionSchema> {
    let operation = ApproveCapabilityElevationOperation::reference();
    schema
        .operation_projection_work_budget(operation, 96)
        .operation_read_field(
            operation,
            select_field::<_, _, _, <CapabilityElevationIdentity as RecordSelection>::Value, _, _>(crate::domain_computation::primary_graph::tests::fixture::ElevationRecords, crate::domain_computation::primary_graph::tests::fixture::CapabilityElevation, crate::domain_computation::primary_graph::tests::fixture::CapabilityElevationFacts, "CapabilityElevationIdentity"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, String, _, _>(crate::domain_computation::primary_graph::tests::fixture::ElevationRecords, crate::domain_computation::primary_graph::tests::fixture::CapabilityElevation, crate::domain_computation::primary_graph::tests::fixture::CapabilityElevationFacts, "CapabilityElevationReason"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <CapabilityElevationStatusField as RecordSelection>::Value, _, _>(crate::domain_computation::primary_graph::tests::fixture::ElevationRecords, crate::domain_computation::primary_graph::tests::fixture::CapabilityElevation, crate::domain_computation::primary_graph::tests::fixture::CapabilityElevationFacts, "CapabilityElevationStatusField"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, u64, _, _>(crate::domain_computation::primary_graph::tests::fixture::ElevationRecords, crate::domain_computation::primary_graph::tests::fixture::CapabilityElevation, crate::domain_computation::primary_graph::tests::fixture::CapabilityElevationFacts, "CapabilityElevationNotBefore"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, u64, _, _>(crate::domain_computation::primary_graph::tests::fixture::ElevationRecords, crate::domain_computation::primary_graph::tests::fixture::CapabilityElevation, crate::domain_computation::primary_graph::tests::fixture::CapabilityElevationFacts, "CapabilityElevationNotAfter"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, String, _, _>(crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords, crate::domain_computation::primary_graph::tests::fixture::CapabilityReview, crate::domain_computation::primary_graph::tests::fixture::CapabilityReviewFacts, "CapabilityReviewIdentity"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <CapabilityReviewKindField as RecordSelection>::Value, _, _>(crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords, crate::domain_computation::primary_graph::tests::fixture::CapabilityReview, crate::domain_computation::primary_graph::tests::fixture::CapabilityReviewFacts, "CapabilityReviewKindField"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <CapabilityReviewStatusField as RecordSelection>::Value, _, _>(crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords, crate::domain_computation::primary_graph::tests::fixture::CapabilityReview, crate::domain_computation::primary_graph::tests::fixture::CapabilityReviewFacts, "CapabilityReviewStatusField"),
        )
        .operation_read_relation(operation, CapabilityElevationRequester::reference())
        .operation_read_relation(operation, CapabilityElevationApprover::reference())
        .operation_read_relation(operation, CapabilityElevationGrant::reference())
        .operation_read_relation(operation, CapabilityElevationResource::reference())
        .operation_read_relation(operation, CapabilityElevationReview::reference())
        .operation_read_relation(operation, CapabilityReviewResource::reference())
        .operation_read_relation(operation, CapabilityReviewer::reference())
        .operation_write(
            operation,
            select_field::<_, _, _, <CapabilityElevationStatusField as RecordSelection>::Value, _, _>(crate::domain_computation::primary_graph::tests::fixture::ElevationRecords, crate::domain_computation::primary_graph::tests::fixture::CapabilityElevation, crate::domain_computation::primary_graph::tests::fixture::CapabilityElevationFacts, "CapabilityElevationStatusField"),
        )
        .operation_link(operation, CapabilityElevationApprover::reference())
        .capability(contract())
}

pub fn contract() -> ApplicationCapabilityContract<
    IdentityExecutionSchema,
    ApproveElevationCapability,
    ApproveCapabilityElevationOperation,
    ApproveElevationInput,
> {
    ApplicationCapabilityContractBuilder::new(
        ApproveElevationCapability::reference(),
        ApproveCapabilityElevationOperation::reference(),
        CapabilityGrant::reference(),
    )
    .target(command_target(CapabilityAction::ApproveElevation))
    .constraints(command_constraints())
    .delegation(delegation())
    .composition(composition())
    .elevation(ApplicationCapabilityElevationRule::not_applicable())
    .build()
}

pub fn composition() -> ApplicationCapabilityComposition {
    let allow = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
        .forward(CapabilityGrantor::reference())
        .forward(CapabilityResource::reference())
        .allow(Account::reference());
    let conflict = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
        .forward(CapabilityConflictingBeneficiary::reference())
        .deny(Account::reference());
    let requester = ApplicationCapabilityGraphClause::new(
        ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
            .forward(CapabilityElevationRequester::reference())
            .forward(CapabilityElevationGrant::reference())
            .forward(CapabilityResource::reference())
            .deny(Account::reference()),
    )
    .anchored([ApplicationCapabilityPathContextAnchor::after_forward(
        CapabilityElevationRequester::reference(),
        CapabilityElevationSlot::reference(),
    )]);
    let graph =
        |path| ApplicationCapabilityGraphRule::any([ApplicationCapabilityGraphClause::new(path)]);
    ApplicationCapabilityComposition::new(
        ApplicationCapabilityDecisionComposition::new(
            ApplicationCapabilityAllowRule::new(graph(allow)),
            ApplicationCapabilityDenyRule::not_applicable(),
            ApplicationCapabilityConflictRule::when(graph(conflict)),
        ),
        ApplicationCapabilityActorComposition::new(
            ApplicationCapabilitySeparationOfDutyRule::not_applicable(),
            ApplicationCapabilityDistinctActorRule::when(ApplicationCapabilityGraphRule::any([
                requester,
            ])), worth_query_declaration::facade::application_capability::ApplicationCapabilityRecordedActorRule::not_applicable()),
        command_propagation(),
    )
}
