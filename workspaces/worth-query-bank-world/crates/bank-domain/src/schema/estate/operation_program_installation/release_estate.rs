use crate::schema::{
    AccountRecords, EstateCase, EstateCaseRecord, EstateRecords, LegalAuthority,
    LegalAuthorityRecord, MandatoryReview, MandatoryReviewRecord, Principal, PrincipalIdentity,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder;

use crate::schema::{
    BankSchema, EstateCaseIdentityField, EstateCaseStatusField, EstateExecutor,
    LegalAuthorityEstate, LegalAuthorityHolder, LegalAuthorityIdentityField,
    LegalAuthorityRecognizedField, MandatoryReviewIdentityField, MandatoryReviewKindField,
    MandatoryReviewStatusField, PrincipalIdentityField, ReleaseEstateOperation, ReviewEstate,
    ReviewPrincipal,
};

pub(super) fn install(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let operation = ReleaseEstateOperation::reference();
    schema
        .operation_projection_work_budget(operation, 96)
        .operation_read_field(
            operation,
            select_field::<_, _, _, <EstateCaseIdentityField as RecordSelection>::Value, _, _>(EstateRecords, EstateCase, EstateCaseRecord, "EstateCaseIdentityField"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <EstateCaseStatusField as RecordSelection>::Value, _, _>(EstateRecords, EstateCase, EstateCaseRecord, "EstateCaseStatusField"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(AccountRecords, Principal, PrincipalIdentity, "PrincipalIdentityField"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <LegalAuthorityIdentityField as RecordSelection>::Value, _, _>(EstateRecords, LegalAuthority, LegalAuthorityRecord, "LegalAuthorityIdentityField"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <LegalAuthorityRecognizedField as RecordSelection>::Value, _, _>(EstateRecords, LegalAuthority, LegalAuthorityRecord, "LegalAuthorityRecognizedField"),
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
        .operation_read_relation(operation, EstateExecutor::reference())
        .operation_read_relation(operation, LegalAuthorityEstate::reference())
        .operation_read_relation(operation, LegalAuthorityHolder::reference())
        .operation_read_relation(operation, ReviewEstate::reference())
        .operation_read_relation(operation, ReviewPrincipal::reference())
        .operation_write(
            operation,
            select_field::<_, _, _, <EstateCaseStatusField as RecordSelection>::Value, _, _>(EstateRecords, EstateCase, EstateCaseRecord, "EstateCaseStatusField"),
        )
}
