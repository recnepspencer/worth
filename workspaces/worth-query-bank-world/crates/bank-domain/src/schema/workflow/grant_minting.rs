use crate::schema::{
    AccountAuthorization, AccountRecords, ApprovalRecords, ApprovedBusinessPaymentGrantFacts,
    AuthorizationIdentity, AuthorizationScope,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::{
    application_schema::ApplicationSchemaDeclarationBuilder, worth_query_operation_creates,
    worth_query_operation_links, worth_query_operation_reads,
};

use crate::schema::{
    AccountAuthorizationIdentity, AccountAuthorizedUser, AuthorizationAccount, AuthorizationRole,
    BankSchema, InitiateBusinessPaymentOperation,
};

use super::{
    ApprovedBusinessPaymentGrant, ApprovedBusinessPaymentGrantAction,
    ApprovedBusinessPaymentGrantDelegationLimit, ApprovedBusinessPaymentGrantGrantee,
    ApprovedBusinessPaymentGrantGrantor, ApprovedBusinessPaymentGrantNotAfter,
    ApprovedBusinessPaymentGrantNotBefore, ApprovedBusinessPaymentGrantPurpose,
    ApprovedBusinessPaymentGrantResource, ApprovedBusinessPaymentGrantStatus,
    ApprovedBusinessPaymentGrantWorkflow,
};

// Initiating a business payment grants its approval workflow to every
// Approver on the source account, so the initiation reads the account's
// authorizations and authors one grant per approver.

worth_query_operation_reads!(InitiateBusinessPaymentOperation => [AccountAuthorizedUser, AuthorizationAccount]);
worth_query_operation_creates!(InitiateBusinessPaymentOperation => [ApprovedBusinessPaymentGrant]);

worth_query_operation_links!(
    InitiateBusinessPaymentOperation => [
        ApprovedBusinessPaymentGrantResource,
        ApprovedBusinessPaymentGrantGrantor,
        ApprovedBusinessPaymentGrantGrantee
    ]
);

pub(crate) fn install_payment_approval_grant_minting(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let operation = InitiateBusinessPaymentOperation::reference;
    schema
        .operation_read_relation(operation(), AccountAuthorizedUser::reference())
        .operation_read_relation(operation(), AuthorizationAccount::reference())
        .operation_read_field(
            operation(),
            select_field::<_, _, _, <AccountAuthorizationIdentity as RecordSelection>::Value, _, _>(
                AccountRecords,
                AccountAuthorization,
                AuthorizationIdentity,
                "AccountAuthorizationIdentity",
            ),
        )
        .operation_read_field(
            operation(),
            select_field::<_, _, _, <AuthorizationRole as RecordSelection>::Value, _, _>(
                AccountRecords,
                AccountAuthorization,
                AuthorizationScope,
                "AuthorizationRole",
            ),
        )
        .operation_create(operation(), ApprovedBusinessPaymentGrant::reference())
        .operation_write(
            operation(),
            select_field::<
                _,
                _,
                _,
                <ApprovedBusinessPaymentGrantAction as RecordSelection>::Value,
                _,
                _,
            >(
                ApprovalRecords,
                ApprovedBusinessPaymentGrant,
                ApprovedBusinessPaymentGrantFacts,
                "ApprovedBusinessPaymentGrantAction",
            ),
        )
        .operation_write(
            operation(),
            select_field::<
                _,
                _,
                _,
                <ApprovedBusinessPaymentGrantPurpose as RecordSelection>::Value,
                _,
                _,
            >(
                ApprovalRecords,
                ApprovedBusinessPaymentGrant,
                ApprovedBusinessPaymentGrantFacts,
                "ApprovedBusinessPaymentGrantPurpose",
            ),
        )
        .operation_write(
            operation(),
            select_field::<
                _,
                _,
                _,
                <ApprovedBusinessPaymentGrantStatus as RecordSelection>::Value,
                _,
                _,
            >(
                ApprovalRecords,
                ApprovedBusinessPaymentGrant,
                ApprovedBusinessPaymentGrantFacts,
                "ApprovedBusinessPaymentGrantStatus",
            ),
        )
        .operation_write(
            operation(),
            select_field::<
                _,
                _,
                _,
                <ApprovedBusinessPaymentGrantWorkflow as RecordSelection>::Value,
                _,
                _,
            >(
                ApprovalRecords,
                ApprovedBusinessPaymentGrant,
                ApprovedBusinessPaymentGrantFacts,
                "ApprovedBusinessPaymentGrantWorkflow",
            ),
        )
        .operation_write(
            operation(),
            select_field::<
                _,
                _,
                _,
                <ApprovedBusinessPaymentGrantNotBefore as RecordSelection>::Value,
                _,
                _,
            >(
                ApprovalRecords,
                ApprovedBusinessPaymentGrant,
                ApprovedBusinessPaymentGrantFacts,
                "ApprovedBusinessPaymentGrantNotBefore",
            ),
        )
        .operation_write(
            operation(),
            select_field::<
                _,
                _,
                _,
                <ApprovedBusinessPaymentGrantNotAfter as RecordSelection>::Value,
                _,
                _,
            >(
                ApprovalRecords,
                ApprovedBusinessPaymentGrant,
                ApprovedBusinessPaymentGrantFacts,
                "ApprovedBusinessPaymentGrantNotAfter",
            ),
        )
        .operation_write(
            operation(),
            select_field::<
                _,
                _,
                _,
                <ApprovedBusinessPaymentGrantDelegationLimit as RecordSelection>::Value,
                _,
                _,
            >(
                ApprovalRecords,
                ApprovedBusinessPaymentGrant,
                ApprovedBusinessPaymentGrantFacts,
                "ApprovedBusinessPaymentGrantDelegationLimit",
            ),
        )
        .operation_link(
            operation(),
            ApprovedBusinessPaymentGrantResource::reference(),
        )
        .operation_link(
            operation(),
            ApprovedBusinessPaymentGrantGrantor::reference(),
        )
        .operation_link(
            operation(),
            ApprovedBusinessPaymentGrantGrantee::reference(),
        )
}
