use crate::schema::{
    AccountRecords, EstateCase, EstateCaseRecord, EstateRecords, LegalAuthority,
    LegalAuthorityRecord, Principal, PrincipalIdentity,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder;

use crate::schema::{
    BankSchema, EstateCaseIdentityField, EstateExecutor, LegalAuthorityEstate,
    LegalAuthorityHolder, LegalAuthorityIdentityField, LegalAuthorityRecognizedField,
    PrincipalIdentityField, RecognizeEstateExecutorOperation,
};

pub(super) fn install(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let operation = RecognizeEstateExecutorOperation::reference();
    schema
        .operation_projection_work_budget(operation, 48)
        .operation_read_field(
            operation,
            select_field::<_, _, _, <EstateCaseIdentityField as RecordSelection>::Value, _, _>(EstateRecords, EstateCase, EstateCaseRecord, "EstateCaseIdentityField"),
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
            select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(AccountRecords, Principal, PrincipalIdentity, "PrincipalIdentityField"),
        )
        .operation_read_relation(operation, LegalAuthorityEstate::reference())
        .operation_read_relation(operation, LegalAuthorityHolder::reference())
        .operation_read_relation(operation, EstateExecutor::reference())
        .operation_link(operation, EstateExecutor::reference())
}
