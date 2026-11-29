use crate::schema::{
    AccountProfile, AccountRecords, AccountState, AuthorizationIdentity, AuthorizationScope,
    Identity, PaymentIdentity, PaymentRecords, PaymentState, PaymentValue,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder;

use super::entities::{
    Account, AccountAuthorization, Approval, JournalEntry, PaymentIntent, Posting,
};
use super::fields::{
    AccountAuthorizationIdentity, AccountDisplayName, AccountIdentity, AccountingRevision,
    AuthorizationRole, Kind, PaymentAmount, PaymentIdentityField, PaymentStatusField, Status,
};
use super::money_movement_program::MoneyMovementProgram;
use super::operations::*;
use super::relations::{
    AccountAuthorizedUser, ApprovalPrincipal, AuthorizationAccount, BusinessAccount,
    InstitutionAccount, JournalReversal, PaymentApproval, PaymentBusiness, PaymentDestination,
    PaymentInitiator, PaymentSource, PersonalOwner,
};
use super::workflow::ApprovedPaymentSettlementEffect;
use super::BankSchema;

pub(super) fn install_account_creation_program(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    schema
        .operation_create(
            CreatePersonalAccountOperation::reference(),
            Account::reference(),
        )
        .operation_write(
            CreatePersonalAccountOperation::reference(),
            select_field::<_, _, _, <AccountIdentity as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                Identity,
                "AccountIdentity",
            ),
        )
        .operation_write(
            CreatePersonalAccountOperation::reference(),
            select_field::<_, _, _, <AccountDisplayName as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountProfile,
                "AccountDisplayName",
            ),
        )
        .operation_write(
            CreatePersonalAccountOperation::reference(),
            select_field::<_, _, _, <AccountingRevision as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "AccountingRevision",
            ),
        )
        .operation_write(
            CreatePersonalAccountOperation::reference(),
            select_field::<_, _, _, <Kind as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountProfile,
                "Kind",
            ),
        )
        .operation_write(
            CreatePersonalAccountOperation::reference(),
            select_field::<_, _, _, <Status as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "Status",
            ),
        )
        .operation_link(
            CreatePersonalAccountOperation::reference(),
            PersonalOwner::reference(),
        )
        .operation_link(
            CreatePersonalAccountOperation::reference(),
            InstitutionAccount::reference(),
        )
        .operation_create(
            CreateBusinessAccountOperation::reference(),
            Account::reference(),
        )
        .operation_write(
            CreateBusinessAccountOperation::reference(),
            select_field::<_, _, _, <AccountIdentity as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                Identity,
                "AccountIdentity",
            ),
        )
        .operation_write(
            CreateBusinessAccountOperation::reference(),
            select_field::<_, _, _, <AccountDisplayName as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountProfile,
                "AccountDisplayName",
            ),
        )
        .operation_write(
            CreateBusinessAccountOperation::reference(),
            select_field::<_, _, _, <AccountingRevision as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "AccountingRevision",
            ),
        )
        .operation_write(
            CreateBusinessAccountOperation::reference(),
            select_field::<_, _, _, <Kind as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountProfile,
                "Kind",
            ),
        )
        .operation_write(
            CreateBusinessAccountOperation::reference(),
            select_field::<_, _, _, <Status as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "Status",
            ),
        )
        .operation_link(
            CreateBusinessAccountOperation::reference(),
            BusinessAccount::reference(),
        )
        .operation_link(
            CreateBusinessAccountOperation::reference(),
            InstitutionAccount::reference(),
        )
}

pub(super) fn install_money_programs(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    schema
        .operation_create(
            ApplyOpeningFundingOperation::reference(),
            JournalEntry::reference(),
        )
        .operation_create(
            ApplyOpeningFundingOperation::reference(),
            Posting::reference(),
        )
        .money_movement_program(ApplyOpeningFundingOperation::reference())
        .operation_create(DepositOperation::reference(), JournalEntry::reference())
        .operation_create(DepositOperation::reference(), Posting::reference())
        .money_movement_program(DepositOperation::reference())
        .operation_create(WithdrawOperation::reference(), JournalEntry::reference())
        .operation_create(WithdrawOperation::reference(), Posting::reference())
        .money_movement_program(WithdrawOperation::reference())
        .operation_create(
            ReverseJournalOperation::reference(),
            JournalEntry::reference(),
        )
        .operation_create(ReverseJournalOperation::reference(), Posting::reference())
        .money_movement_program(ReverseJournalOperation::reference())
        .operation_link(
            ReverseJournalOperation::reference(),
            JournalReversal::reference(),
        )
}

pub(super) fn install_payment_program(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    schema
        .operation_create(
            InitiateBusinessPaymentOperation::reference(),
            PaymentIntent::reference(),
        )
        .operation_link(
            InitiateBusinessPaymentOperation::reference(),
            PaymentSource::reference(),
        )
        .operation_link(
            InitiateBusinessPaymentOperation::reference(),
            PaymentDestination::reference(),
        )
        .operation_link(
            InitiateBusinessPaymentOperation::reference(),
            PaymentInitiator::reference(),
        )
        .operation_link(
            InitiateBusinessPaymentOperation::reference(),
            PaymentBusiness::reference(),
        )
        .operation_write(
            InitiateBusinessPaymentOperation::reference(),
            select_field::<_, _, _, <PaymentIdentityField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                PaymentIntent,
                PaymentIdentity,
                "PaymentIdentityField",
            ),
        )
        .operation_write(
            InitiateBusinessPaymentOperation::reference(),
            select_field::<_, _, _, <PaymentAmount as RecordSelection>::Value, _, _>(
                PaymentRecords,
                PaymentIntent,
                PaymentValue,
                "PaymentAmount",
            ),
        )
        .operation_write(
            InitiateBusinessPaymentOperation::reference(),
            select_field::<_, _, _, <PaymentStatusField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                PaymentIntent,
                PaymentState,
                "PaymentStatusField",
            ),
        )
        .operation_write(
            RejectPaymentOperation::reference(),
            select_field::<_, _, _, <PaymentStatusField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                PaymentIntent,
                PaymentState,
                "PaymentStatusField",
            ),
        )
        .operation_create(RejectPaymentOperation::reference(), Approval::reference())
        .operation_link(
            RejectPaymentOperation::reference(),
            PaymentApproval::reference(),
        )
        .operation_link(
            RejectPaymentOperation::reference(),
            ApprovalPrincipal::reference(),
        )
}

pub(super) fn install_approved_payment_program(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    schema
        .operation_create(ApprovePaymentOperation::reference(), Approval::reference())
        .operation_create(
            ApprovePaymentOperation::reference(),
            JournalEntry::reference(),
        )
        .operation_create(ApprovePaymentOperation::reference(), Posting::reference())
        .operation_link(
            ApprovePaymentOperation::reference(),
            PaymentApproval::reference(),
        )
        .operation_link(
            ApprovePaymentOperation::reference(),
            ApprovalPrincipal::reference(),
        )
        .operation_write(
            ApprovePaymentOperation::reference(),
            select_field::<_, _, _, <PaymentStatusField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                PaymentIntent,
                PaymentState,
                "PaymentStatusField",
            ),
        )
        .operation_emit(
            ApprovePaymentOperation::reference(),
            ApprovedPaymentSettlementEffect::reference(),
        )
        .money_movement_program(ApprovePaymentOperation::reference())
}

pub(super) fn install_authorization_program(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    schema
        .operation_create(
            GrantAccountAuthorizationOperation::reference(),
            AccountAuthorization::reference(),
        )
        .operation_write(
            GrantAccountAuthorizationOperation::reference(),
            select_field::<_, _, _, <AccountAuthorizationIdentity as RecordSelection>::Value, _, _>(
                AccountRecords,
                AccountAuthorization,
                AuthorizationIdentity,
                "AccountAuthorizationIdentity",
            ),
        )
        .operation_write(
            GrantAccountAuthorizationOperation::reference(),
            select_field::<_, _, _, <AuthorizationRole as RecordSelection>::Value, _, _>(
                AccountRecords,
                AccountAuthorization,
                AuthorizationScope,
                "AuthorizationRole",
            ),
        )
        .operation_link(
            GrantAccountAuthorizationOperation::reference(),
            AccountAuthorizedUser::reference(),
        )
        .operation_link(
            GrantAccountAuthorizationOperation::reference(),
            AuthorizationAccount::reference(),
        )
        .operation_unlink(
            RevokeAccountAuthorizationOperation::reference(),
            AccountAuthorizedUser::reference(),
        )
        .operation_unlink(
            RevokeAccountAuthorizationOperation::reference(),
            AuthorizationAccount::reference(),
        )
        .operation_delete(
            RevokeAccountAuthorizationOperation::reference(),
            AccountAuthorization::reference(),
        )
}
