//! Installed access for the SendMoney operation.
use crate::schema::money_movement_program::MoneyMovementProgram;
use crate::schema::{
    Account, AccountRecords, AccountState, Identity, Principal, PrincipalIdentity,
};
use crate::schema::{
    AccountIdentity, AccountingRevision, BankSchema, JournalEntry, PersonalOwner, Posting,
    PrincipalIdentityField, SendMoneyOperation, Status,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::application_schema::{
    ApplicationDeclaredOperation, ApplicationSchemaDeclarationBuilder,
};

impl worth_query_decl::facade::application_schema::OperationRequiresAbility<SendMoneyOperation>
    for crate::authorization::SendPersonalFunds
{
}

impl ApplicationDeclaredOperation<BankSchema> for SendMoneyOperation {
    fn declare_access(
        schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
        schema
            .operation_requires_ability(
                Self::reference(),
                crate::authorization::SendPersonalFunds::reference(),
            )
            .operation_create(Self::reference(), JournalEntry::reference())
            .operation_create(Self::reference(), Posting::reference())
            .money_movement_program(Self::reference())
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, <AccountIdentity as RecordSelection>::Value, _, _>(
                    AccountRecords,
                    Account,
                    Identity,
                    "AccountIdentity",
                ),
            )
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, <AccountingRevision as RecordSelection>::Value, _, _>(
                    AccountRecords,
                    Account,
                    AccountState,
                    "AccountingRevision",
                ),
            )
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, <Status as RecordSelection>::Value, _, _>(
                    AccountRecords,
                    Account,
                    AccountState,
                    "Status",
                ),
            )
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(
                    AccountRecords,
                    Principal,
                    PrincipalIdentity,
                    "PrincipalIdentityField",
                ),
            )
            .operation_read_relation(Self::reference(), PersonalOwner::reference())
    }
}
