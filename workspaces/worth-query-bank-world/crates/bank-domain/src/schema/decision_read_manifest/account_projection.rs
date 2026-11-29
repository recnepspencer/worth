use crate::schema::{
    Account, AccountProfile, AccountRecords, AccountState, Business, BusinessIdentity, Identity,
    Institution, InstitutionIdentity, JournalEntry, JournalIdentity, JournalState, PaymentRecords,
    Posting, PostingIdentity, PostingValue, Principal, PrincipalIdentity,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::application_schema::{
    ApplicationOperationRef, ApplicationSchemaDeclarationBuilder, OperationReads,
};

use super::super::authentication::PrincipalIdentityField;
use super::super::fields::{
    AccountDisplayName, AccountIdentity, AccountingRevision, BusinessIdentityField,
    InstitutionIdentityField, JournalIdentityField, JournalPurpose, Kind, PostingAmount,
    PostingIdentityField, Purpose, Status,
};
use super::super::relations::{
    BusinessAccount, InstitutionAccount, JournalPosting, JournalReversal, PersonalOwner,
    PostingAccount,
};
use super::super::BankSchema;

pub(super) fn install_account_projection_reads<Operation, Input>(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
    operation: ApplicationOperationRef<BankSchema, Operation, Input>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema>
where
    InstitutionAccount: OperationReads<Operation>,
    PersonalOwner: OperationReads<Operation>,
    BusinessAccount: OperationReads<Operation>,
{
    schema
        .operation_read_field(
            operation,
            select_field::<_, _, _, <AccountIdentity as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                Identity,
                "AccountIdentity",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <AccountingRevision as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "AccountingRevision",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <InstitutionIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Institution,
                InstitutionIdentity,
                "InstitutionIdentityField",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <Kind as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountProfile,
                "Kind",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Principal,
                PrincipalIdentity,
                "PrincipalIdentityField",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <BusinessIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Business,
                BusinessIdentity,
                "BusinessIdentityField",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <Status as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "Status",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <AccountDisplayName as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountProfile,
                "AccountDisplayName",
            ),
        )
        .operation_read_relation(operation, InstitutionAccount::reference())
        .operation_read_relation(operation, PersonalOwner::reference())
        .operation_read_relation(operation, BusinessAccount::reference())
}

pub(super) fn install_accounting_projection_reads<Operation, Input>(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
    operation: ApplicationOperationRef<BankSchema, Operation, Input>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema>
where
    InstitutionAccount: OperationReads<Operation>,
    PersonalOwner: OperationReads<Operation>,
    BusinessAccount: OperationReads<Operation>,
    PostingAccount: OperationReads<Operation>,
    JournalPosting: OperationReads<Operation>,
    JournalReversal: OperationReads<Operation>,
{
    install_account_projection_reads(schema, operation)
        .operation_read_field(
            operation,
            select_field::<_, _, _, <JournalIdentityField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                JournalEntry,
                JournalIdentity,
                "JournalIdentityField",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <JournalPurpose as RecordSelection>::Value, _, _>(
                PaymentRecords,
                JournalEntry,
                JournalState,
                "JournalPurpose",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <PostingIdentityField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                Posting,
                PostingIdentity,
                "PostingIdentityField",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <Purpose as RecordSelection>::Value, _, _>(
                PaymentRecords,
                Posting,
                PostingValue,
                "Purpose",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <PostingAmount as RecordSelection>::Value, _, _>(
                PaymentRecords,
                Posting,
                PostingValue,
                "PostingAmount",
            ),
        )
        .operation_read_relation(operation, PostingAccount::reference())
        .operation_read_relation(operation, JournalPosting::reference())
        .operation_read_relation(operation, JournalReversal::reference())
}
