use crate::schema::{
    Account, AccountRecords, AuthorizationIdentity, AuthorizationScope, Business, BusinessIdentity,
    Identity, Institution, InstitutionIdentity, PaymentIdentity, PaymentIntent, PaymentRecords,
    Principal, PrincipalIdentity,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::application_schema::{
    ApplicationOperationRef, ApplicationSchemaDeclarationBuilder, OperationReads,
};

use super::authentication::PrincipalIdentityField;
use super::entities::AccountAuthorization;
use super::fields::{
    AccountAuthorizationIdentity, AccountIdentity, AuthorizationRole, BusinessIdentityField,
    InstitutionIdentityField, PaymentIdentityField,
};
use super::operations::*;
use super::relations::{
    AccountAuthorizedUser, AuthorizationAccount, BusinessAccount, InstitutionAccount,
    InstitutionCashAccount, JournalPosting, JournalReversal, PersonalOwner, PostingAccount,
};
use super::workflow::{
    ApprovedBusinessPaymentAdvanceOperation, ApprovedBusinessPaymentApprovalOperation,
    ApprovedBusinessPaymentAuthoringOperation, ApprovedBusinessPaymentInstanceStartOperation,
};
use super::BankSchema;

mod account_projection;
mod payment_projection;

use account_projection::{install_account_projection_reads, install_accounting_projection_reads};
use payment_projection::install_payment_projection_reads;

pub(super) fn install_account_decision_reads(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let schema = install_account_creation_reads(schema);
    let schema = install_account_access_reads(schema);
    install_account_operation_budgets(schema)
}

pub(super) fn install_payment_decision_reads(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let schema = install_money_movement_reads(schema);
    let schema = install_payment_reads(schema);
    install_payment_operation_budgets(schema)
}

fn install_account_creation_reads(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    schema
        .operation_read_field(
            CreatePersonalAccountOperation::reference(),
            select_field::<_, _, _, <InstitutionIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Institution,
                InstitutionIdentity,
                "InstitutionIdentityField",
            ),
        )
        .operation_read_field(
            CreatePersonalAccountOperation::reference(),
            select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Principal,
                PrincipalIdentity,
                "PrincipalIdentityField",
            ),
        )
        .operation_read_relation(
            CreatePersonalAccountOperation::reference(),
            PersonalOwner::reference(),
        )
        .operation_read_field(
            CreateBusinessAccountOperation::reference(),
            select_field::<_, _, _, <InstitutionIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Institution,
                InstitutionIdentity,
                "InstitutionIdentityField",
            ),
        )
        .operation_read_field(
            CreateBusinessAccountOperation::reference(),
            select_field::<_, _, _, <BusinessIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Business,
                BusinessIdentity,
                "BusinessIdentityField",
            ),
        )
        .operation_read_relation(
            CreateBusinessAccountOperation::reference(),
            BusinessAccount::reference(),
        )
}

fn install_money_movement_reads(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let schema =
        install_institution_movement_reads(schema, ApplyOpeningFundingOperation::reference());
    let schema = install_institution_movement_reads(schema, DepositOperation::reference());
    let schema = install_institution_movement_reads(schema, WithdrawOperation::reference());
    install_reversal_reads(schema)
}

fn install_institution_movement_reads<Operation, Input>(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
    operation: ApplicationOperationRef<BankSchema, Operation, Input>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema>
where
    InstitutionAccount: OperationReads<Operation>,
    InstitutionCashAccount: OperationReads<Operation>,
    PersonalOwner: OperationReads<Operation>,
    BusinessAccount: OperationReads<Operation>,
    PostingAccount: OperationReads<Operation>,
    JournalPosting: OperationReads<Operation>,
    JournalReversal: OperationReads<Operation>,
{
    install_accounting_projection_reads(schema, operation)
        .operation_read_relation(operation, InstitutionCashAccount::reference())
}

fn install_reversal_reads(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    install_accounting_projection_reads(schema, ReverseJournalOperation::reference())
}

fn install_payment_reads(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let schema =
        install_account_projection_reads(schema, InitiateBusinessPaymentOperation::reference());
    let schema = install_account_projection_reads(schema, RejectPaymentOperation::reference());
    install_payment_projection_reads(schema, RejectPaymentOperation::reference())
}

pub(super) fn install_approved_payment_reads(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let schema = install_accounting_projection_reads(schema, ApprovePaymentOperation::reference());
    install_payment_projection_reads(schema, ApprovePaymentOperation::reference())
}

fn install_account_access_reads(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let schema =
        install_account_projection_reads(schema, GrantAccountAuthorizationOperation::reference())
            .operation_read_relation(
                GrantAccountAuthorizationOperation::reference(),
                AccountAuthorizedUser::reference(),
            )
            .operation_read_relation(
                GrantAccountAuthorizationOperation::reference(),
                AuthorizationAccount::reference(),
            )
            .operation_read_field(
                GrantAccountAuthorizationOperation::reference(),
                select_field::<
                    _,
                    _,
                    _,
                    <AccountAuthorizationIdentity as RecordSelection>::Value,
                    _,
                    _,
                >(
                    AccountRecords,
                    AccountAuthorization,
                    AuthorizationIdentity,
                    "AccountAuthorizationIdentity",
                ),
            )
            .operation_read_field(
                GrantAccountAuthorizationOperation::reference(),
                select_field::<_, _, _, <AuthorizationRole as RecordSelection>::Value, _, _>(
                    AccountRecords,
                    AccountAuthorization,
                    AuthorizationScope,
                    "AuthorizationRole",
                ),
            );
    schema
        .operation_read_field(
            RevokeAccountAuthorizationOperation::reference(),
            select_field::<_, _, _, <AccountIdentity as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                Identity,
                "AccountIdentity",
            ),
        )
        .operation_read_field(
            RevokeAccountAuthorizationOperation::reference(),
            select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Principal,
                PrincipalIdentity,
                "PrincipalIdentityField",
            ),
        )
        .operation_read_entity(
            RevokeAccountAuthorizationOperation::reference(),
            AccountAuthorization::reference(),
        )
        .operation_read_relation(
            RevokeAccountAuthorizationOperation::reference(),
            AccountAuthorizedUser::reference(),
        )
        .operation_read_relation(
            RevokeAccountAuthorizationOperation::reference(),
            AuthorizationAccount::reference(),
        )
        .operation_read_field(
            RevokeAccountAuthorizationOperation::reference(),
            select_field::<_, _, _, <AuthorizationRole as RecordSelection>::Value, _, _>(
                AccountRecords,
                AccountAuthorization,
                AuthorizationScope,
                "AuthorizationRole",
            ),
        )
        .operation_read_field(
            RevokeAccountAuthorizationOperation::reference(),
            select_field::<_, _, _, <AccountAuthorizationIdentity as RecordSelection>::Value, _, _>(
                AccountRecords,
                AccountAuthorization,
                AuthorizationIdentity,
                "AccountAuthorizationIdentity",
            ),
        )
}

fn install_account_operation_budgets(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    schema
        .operation_projection_work_budget(CreatePersonalAccountOperation::reference(), 256)
        .operation_projection_work_budget(CreateBusinessAccountOperation::reference(), 256)
        .operation_projection_work_budget(GrantAccountAuthorizationOperation::reference(), 512)
        .operation_projection_work_budget(RevokeAccountAuthorizationOperation::reference(), 512)
}

fn install_payment_operation_budgets(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    schema
        .operation_read_field(
            ApprovedBusinessPaymentAuthoringOperation::reference(),
            select_field::<_, _, _, <PaymentIdentityField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                PaymentIntent,
                PaymentIdentity,
                "PaymentIdentityField",
            ),
        )
        .operation_read_field(
            ApprovedBusinessPaymentApprovalOperation::reference(),
            select_field::<_, _, _, <PaymentIdentityField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                PaymentIntent,
                PaymentIdentity,
                "PaymentIdentityField",
            ),
        )
        .operation_read_field(
            ApprovedBusinessPaymentInstanceStartOperation::reference(),
            select_field::<_, _, _, <PaymentIdentityField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                PaymentIntent,
                PaymentIdentity,
                "PaymentIdentityField",
            ),
        )
        .operation_read_field(
            ApprovedBusinessPaymentAdvanceOperation::reference(),
            select_field::<_, _, _, <PaymentIdentityField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                PaymentIntent,
                PaymentIdentity,
                "PaymentIdentityField",
            ),
        )
        .operation_projection_work_budget(ApplyOpeningFundingOperation::reference(), 4_096)
        .operation_projection_work_budget(DepositOperation::reference(), 4_096)
        .operation_projection_work_budget(WithdrawOperation::reference(), 4_096)
        .operation_projection_work_budget(SendMoneyOperation::reference(), 8_192)
        .operation_projection_work_budget(InitiateBusinessPaymentOperation::reference(), 8_192)
        .operation_projection_work_budget(
            ApprovedBusinessPaymentAuthoringOperation::reference(),
            1_024,
        )
        .operation_projection_work_budget(
            ApprovedBusinessPaymentApprovalOperation::reference(),
            1_024,
        )
        .operation_projection_work_budget(
            ApprovedBusinessPaymentInstanceStartOperation::reference(),
            1_024,
        )
        .operation_projection_work_budget(
            ApprovedBusinessPaymentAdvanceOperation::reference(),
            1_024,
        )
        .operation_projection_work_budget(ApprovePaymentOperation::reference(), 8_192)
        .operation_projection_work_budget(RejectPaymentOperation::reference(), 512)
        .operation_projection_work_budget(ReverseJournalOperation::reference(), 8_192)
}
