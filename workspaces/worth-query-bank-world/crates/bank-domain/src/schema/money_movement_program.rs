use crate::schema::{
    Account, AccountRecords, AccountState, JournalEntry, JournalIdentity, JournalState,
    PaymentRecords, Posting, PostingIdentity, PostingValue,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::application_schema::{
    ApplicationOperationRef, ApplicationSchemaDeclarationBuilder, OperationLinks,
};

use super::{
    AccountActivityEffect, AccountingRevision, BankSchema, JournalIdentityField,
    JournalInstitutionContext, JournalPosting, JournalPurpose, PostingAccount,
    PostingAccountSequence, PostingAmount, PostingIdentityField, Purpose,
};

pub(crate) trait MoneyMovementProgram {
    fn money_movement_program<Operation, Input>(
        self,
        operation: ApplicationOperationRef<BankSchema, Operation, Input>,
    ) -> Self
    where
        JournalPosting: OperationLinks<Operation>,
        PostingAccount: OperationLinks<Operation>,
        AccountActivityEffect:
            worth_query_decl::facade::application_schema::OperationEmits<Operation>;
}

impl MoneyMovementProgram for ApplicationSchemaDeclarationBuilder<BankSchema> {
    fn money_movement_program<Operation, Input>(
        self,
        operation: ApplicationOperationRef<BankSchema, Operation, Input>,
    ) -> Self
    where
        JournalPosting: OperationLinks<Operation>,
        PostingAccount: OperationLinks<Operation>,
        AccountActivityEffect:
            worth_query_decl::facade::application_schema::OperationEmits<Operation>,
    {
        self.operation_write(
            operation,
            select_field::<_, _, _, <PostingAmount as RecordSelection>::Value, _, _>(
                PaymentRecords,
                Posting,
                PostingValue,
                "PostingAmount",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <PostingAccountSequence as RecordSelection>::Value, _, _>(
                PaymentRecords,
                Posting,
                PostingValue,
                "PostingAccountSequence",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <PostingIdentityField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                Posting,
                PostingIdentity,
                "PostingIdentityField",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <Purpose as RecordSelection>::Value, _, _>(
                PaymentRecords,
                Posting,
                PostingValue,
                "Purpose",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <JournalIdentityField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                JournalEntry,
                JournalIdentity,
                "JournalIdentityField",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <JournalInstitutionContext as RecordSelection>::Value, _, _>(
                PaymentRecords,
                JournalEntry,
                JournalIdentity,
                "JournalInstitutionContext",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <JournalPurpose as RecordSelection>::Value, _, _>(
                PaymentRecords,
                JournalEntry,
                JournalState,
                "JournalPurpose",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <AccountingRevision as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "AccountingRevision",
            ),
        )
        .operation_link(operation, JournalPosting::reference())
        .operation_link(operation, PostingAccount::reference())
        .operation_emit(operation, AccountActivityEffect::reference())
    }
}
