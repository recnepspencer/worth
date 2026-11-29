use crate::schema::{
    EmergencyAccess, EmergencyAccessRecord, EstateCase, EstateCaseRecord, EstateRecords,
    MandatoryReview, MandatoryReviewRecord,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder;

use super::super::*;
use crate::schema::BankSchema;

pub(super) fn install(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let schema = install_request(schema);
    let schema = install_approval(schema);
    let schema = install_close(schema);
    install_review(schema)
}

fn install_request(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let operation = RequestEstateEmergencyAccessOperation::reference();
    schema
        .operation_projection_work_budget(operation, 32)
        .operation_read_field(
            operation,
            select_field::<_, _, _, <EstateCaseIdentityField as RecordSelection>::Value, _, _>(EstateRecords, EstateCase, EstateCaseRecord, "EstateCaseIdentityField"),
        )
        .operation_create(operation, EmergencyAccess::reference())
        .operation_create(operation, MandatoryReview::reference())
        .operation_write(
            operation,
            select_field::<_, _, _, <EmergencyAccessIdentityField as RecordSelection>::Value, _, _>(EstateRecords, EmergencyAccess, EmergencyAccessRecord, "EmergencyAccessIdentityField"),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <EmergencyAccessReasonField as RecordSelection>::Value, _, _>(EstateRecords, EmergencyAccess, EmergencyAccessRecord, "EmergencyAccessReasonField"),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <EmergencyAccessStatusField as RecordSelection>::Value, _, _>(EstateRecords, EmergencyAccess, EmergencyAccessRecord, "EmergencyAccessStatusField"),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <EmergencyAccessIssuedAtField as RecordSelection>::Value, _, _>(EstateRecords, EmergencyAccess, EmergencyAccessRecord, "EmergencyAccessIssuedAtField"),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <EmergencyAccessExpiresAtField as RecordSelection>::Value, _, _>(EstateRecords, EmergencyAccess, EmergencyAccessRecord, "EmergencyAccessExpiresAtField"),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <MandatoryReviewIdentityField as RecordSelection>::Value, _, _>(EstateRecords, MandatoryReview, MandatoryReviewRecord, "MandatoryReviewIdentityField"),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <MandatoryReviewKindField as RecordSelection>::Value, _, _>(EstateRecords, MandatoryReview, MandatoryReviewRecord, "MandatoryReviewKindField"),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <MandatoryReviewStatusField as RecordSelection>::Value, _, _>(EstateRecords, MandatoryReview, MandatoryReviewRecord, "MandatoryReviewStatusField"),
        )
        .operation_link(operation, EmergencyRequester::reference())
        .operation_link(operation, EmergencyGrant::reference())
        .operation_link(operation, EmergencyReview::reference())
        .operation_link(operation, ReviewEstate::reference())
}

fn install_approval(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let operation = ApproveEstateEmergencyAccessOperation::reference();
    install_lifecycle_reads(schema, operation)
        .operation_write(
            operation,
            select_field::<_, _, _, <EmergencyAccessStatusField as RecordSelection>::Value, _, _>(
                EstateRecords,
                EmergencyAccess,
                EmergencyAccessRecord,
                "EmergencyAccessStatusField",
            ),
        )
        .operation_link(operation, EmergencyApprover::reference())
}

fn install_close(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let operation = RevokeEstateEmergencyAccessOperation::reference();
    install_lifecycle_reads(schema, operation)
        .operation_read_field(
            operation,
            select_field::<_, _, _, <EmergencyAccessClosedAtField as RecordSelection>::Value, _, _>(
                EstateRecords,
                EmergencyAccess,
                EmergencyAccessRecord,
                "EmergencyAccessClosedAtField",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <EmergencyAccessStatusField as RecordSelection>::Value, _, _>(
                EstateRecords,
                EmergencyAccess,
                EmergencyAccessRecord,
                "EmergencyAccessStatusField",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <EmergencyAccessClosedAtField as RecordSelection>::Value, _, _>(
                EstateRecords,
                EmergencyAccess,
                EmergencyAccessRecord,
                "EmergencyAccessClosedAtField",
            ),
        )
}

fn install_review(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let operation = CompleteEstateMandatoryReviewOperation::reference();
    install_lifecycle_reads(schema, operation)
        .operation_read_field(
            operation,
            select_field::<_, _, _, <MandatoryReviewReviewedAtField as RecordSelection>::Value, _, _>(EstateRecords, MandatoryReview, MandatoryReviewRecord, "MandatoryReviewReviewedAtField"),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <MandatoryReviewStatusField as RecordSelection>::Value, _, _>(EstateRecords, MandatoryReview, MandatoryReviewRecord, "MandatoryReviewStatusField"),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <MandatoryReviewReviewedAtField as RecordSelection>::Value, _, _>(EstateRecords, MandatoryReview, MandatoryReviewRecord, "MandatoryReviewReviewedAtField"),
        )
        .operation_link(operation, ReviewPrincipal::reference())
}

fn install_lifecycle_reads<Operation>(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
    operation: worth_query_decl::facade::application_schema::ApplicationOperationRef<
        BankSchema,
        Operation,
        crate::estate::EstateAction,
    >,
) -> ApplicationSchemaDeclarationBuilder<BankSchema>
where
    EmergencyRequester: worth_query_decl::facade::application_schema::OperationReads<Operation>,
    EmergencyApprover: worth_query_decl::facade::application_schema::OperationReads<Operation>,
    EmergencyGrant: worth_query_decl::facade::application_schema::OperationReads<Operation>,
    EmergencyEstate: worth_query_decl::facade::application_schema::OperationReads<Operation>,
    EmergencyReview: worth_query_decl::facade::application_schema::OperationReads<Operation>,
    ReviewEstate: worth_query_decl::facade::application_schema::OperationReads<Operation>,
    ReviewPrincipal: worth_query_decl::facade::application_schema::OperationReads<Operation>,
{
    schema
        .operation_projection_work_budget(operation, 128)
        .operation_read_field(
            operation,
            select_field::<_, _, _, <EmergencyAccessIdentityField as RecordSelection>::Value, _, _>(EstateRecords, EmergencyAccess, EmergencyAccessRecord, "EmergencyAccessIdentityField"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <EmergencyAccessReasonField as RecordSelection>::Value, _, _>(EstateRecords, EmergencyAccess, EmergencyAccessRecord, "EmergencyAccessReasonField"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <EmergencyAccessStatusField as RecordSelection>::Value, _, _>(EstateRecords, EmergencyAccess, EmergencyAccessRecord, "EmergencyAccessStatusField"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <EmergencyAccessIssuedAtField as RecordSelection>::Value, _, _>(EstateRecords, EmergencyAccess, EmergencyAccessRecord, "EmergencyAccessIssuedAtField"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <EmergencyAccessExpiresAtField as RecordSelection>::Value, _, _>(EstateRecords, EmergencyAccess, EmergencyAccessRecord, "EmergencyAccessExpiresAtField"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <MandatoryReviewIdentityField as RecordSelection>::Value, _, _>(EstateRecords, MandatoryReview, MandatoryReviewRecord, "MandatoryReviewIdentityField"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <MandatoryReviewKindField as RecordSelection>::Value, _, _>(EstateRecords, MandatoryReview, MandatoryReviewRecord, "MandatoryReviewKindField"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <MandatoryReviewStatusField as RecordSelection>::Value, _, _>(EstateRecords, MandatoryReview, MandatoryReviewRecord, "MandatoryReviewStatusField"),
        )
        .operation_read_relation(operation, EmergencyRequester::reference())
        .operation_read_relation(operation, EmergencyApprover::reference())
        .operation_read_relation(operation, EmergencyGrant::reference())
        .operation_read_relation(operation, EmergencyEstate::reference())
        .operation_read_relation(operation, EmergencyReview::reference())
        .operation_read_relation(operation, ReviewEstate::reference())
        .operation_read_relation(operation, ReviewPrincipal::reference())
}
