use crate::schema::{
    Account, AccountProfile, AccountRecords, AccountState, Business, BusinessIdentity, EstateCase,
    EstateCaseRecord, EstateRecords, Identity, Institution, InstitutionIdentity, LegalAuthority,
    LegalAuthorityRecord, PaymentRecords, PostingValue, Principal, PrincipalIdentity,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder;

use crate::schema::{
    money_movement_program::MoneyMovementProgram, AccountDisplayName, AccountIdentity,
    AccountingRevision, BankSchema, BusinessAccount, BusinessIdentityField,
    DisburseEstateOperation, EstateAccount, EstateBeneficiary, EstateCaseIdentityField,
    EstateCaseStatusField, EstateExecutor, EstateJointOwner, InstitutionAccount,
    InstitutionIdentityField, JournalEntry, Kind, LegalAuthorityEstate, LegalAuthorityHolder,
    LegalAuthorityIdentityField, LegalAuthorityRecognizedField, PersonalOwner, Posting,
    PostingAccount, PostingAmount, PrincipalIdentityField, Status,
};

pub(super) fn install(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let operation = DisburseEstateOperation::reference();
    schema
        .operation_projection_work_budget(operation, 192)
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
        .operation_read_field(operation, select_field::<_, _, _, <AccountIdentity as RecordSelection>::Value, _, _>(AccountRecords, Account, Identity, "AccountIdentity"))
        .operation_read_field(operation, select_field::<_, _, _, <AccountingRevision as RecordSelection>::Value, _, _>(AccountRecords, Account, AccountState, "AccountingRevision"))
        .operation_read_field(operation, select_field::<_, _, _, <Status as RecordSelection>::Value, _, _>(AccountRecords, Account, AccountState, "Status"))
        .operation_read_field(operation, select_field::<_, _, _, <Kind as RecordSelection>::Value, _, _>(AccountRecords, Account, AccountProfile, "Kind"))
        .operation_read_field(operation, select_field::<_, _, _, <AccountDisplayName as RecordSelection>::Value, _, _>(AccountRecords, Account, AccountProfile, "AccountDisplayName"))
        .operation_read_field(
            operation,
            select_field::<_, _, _, <InstitutionIdentityField as RecordSelection>::Value, _, _>(AccountRecords, Institution, InstitutionIdentity, "InstitutionIdentityField"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <BusinessIdentityField as RecordSelection>::Value, _, _>(AccountRecords, Business, BusinessIdentity, "BusinessIdentityField"),
        )
        .operation_read_field(operation, select_field::<_, _, _, <PostingAmount as RecordSelection>::Value, _, _>(PaymentRecords, Posting, PostingValue, "PostingAmount"))
        .operation_read_relation(operation, EstateAccount::reference())
        .operation_read_relation(operation, EstateBeneficiary::reference())
        .operation_read_relation(operation, EstateJointOwner::reference())
        .operation_read_relation(operation, LegalAuthorityEstate::reference())
        .operation_read_relation(operation, LegalAuthorityHolder::reference())
        .operation_read_relation(operation, EstateExecutor::reference())
        .operation_read_relation(operation, InstitutionAccount::reference())
        .operation_read_relation(operation, PersonalOwner::reference())
        .operation_read_relation(operation, BusinessAccount::reference())
        .operation_read_relation(operation, PostingAccount::reference())
        .operation_create(operation, JournalEntry::reference())
        .operation_create(operation, Posting::reference())
        .money_movement_program(operation)
}
