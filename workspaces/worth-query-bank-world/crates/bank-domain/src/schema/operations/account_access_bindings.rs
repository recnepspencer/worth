use crate::schema::{Account, AccountRecords, Identity};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::{
    application_operation::{
        ApplicationMutationOutputContract, ApplicationMutationOutputRoleDescriptor,
        WorthQueryApplicationDeclaredOutputRole, WorthQueryApplicationOutputRole,
        WorthQueryCreateOutput, WorthQueryExactlyOneOutput, WorthQueryRetireOutput,
    },
    worth_query_mutation_binding, worth_query_structured_value_binding,
};

use crate::model::{AccountAuthorizationId, AccountId};
use crate::proposals::{BankInvariantApprovedProposal, BankProposalDenial};

use super::{
    GrantAccountAuthorization, GrantAccountAuthorizationInputBinding, RevokeAccountAuthorization,
    RevokeAccountAuthorizationInputBinding,
};
use crate::schema::{
    AccountAuthorization, AccountIdentity, BankSchema, GrantAccountAuthorizationOperation,
    RevokeAccountAuthorizationOperation,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccountAccessResult {
    pub authorization: AccountAuthorizationId,
}

worth_query_structured_value_binding!(
    pub AccountAccessResultBinding for AccountAccessResult {
        identity: "bank.operation.account-access.result.v1"
    }
);

worth_query_structured_value_binding!(
    pub AccountAccessDenialBinding for BankProposalDenial {
        identity: "bank.operation.account-access.denial.v1"
    }
);

pub struct GrantAccountAccessOutputs;
pub struct RevokeAccountAccessOutputs;

/// The authorization a grant creates.
pub struct GrantedAccountAuthorizationOutput;

impl WorthQueryApplicationOutputRole for GrantedAccountAuthorizationOutput {
    type Schema = BankSchema;
    type Contract = GrantAccountAccessOutputs;
    type Entity = AccountAuthorization;
    type Action = WorthQueryCreateOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "authorization";
}

/// The authorization a revocation retires.
pub struct RevokedAccountAuthorizationOutput;

impl WorthQueryApplicationOutputRole for RevokedAccountAuthorizationOutput {
    type Schema = BankSchema;
    type Contract = RevokeAccountAccessOutputs;
    type Entity = AccountAuthorization;
    type Action = WorthQueryRetireOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "authorization";
}

impl ApplicationMutationOutputContract<BankSchema> for GrantAccountAccessOutputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] = &[
        <GrantedAccountAuthorizationOutput as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR,
    ];
}

impl ApplicationMutationOutputContract<BankSchema> for RevokeAccountAccessOutputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] = &[
        <RevokedAccountAuthorizationOutput as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR,
    ];
}

fn grant_scope(input: &GrantAccountAuthorization) -> AccountId {
    input.account
}

fn revoke_scope(input: &RevokeAccountAuthorization) -> AccountId {
    input.account
}

worth_query_mutation_binding!(
    pub GrantAccountAccessMutationBinding for GrantAccountAuthorization, schema BankSchema, context crate::schema::BankBindingContext,
    identity "bank.operation.grant-account-authorization.mutation-binding.v1",
    input GrantAccountAuthorizationInputBinding,
    operation GrantAccountAuthorizationOperation,
    result AccountAccessResultBinding,
    decision BankInvariantApprovedProposal,
    denial AccountAccessDenialBinding,
    handler identity "bank.operation.grant-account-authorization.handler.v1",
    program required,
    outputs GrantAccountAccessOutputs,
    scope AccountIdentity,
    field select_field::<_, _, _, <AccountIdentity as RecordSelection>::Value, _, _>(AccountRecords, Account, Identity, "AccountIdentity"),
    value grant_scope,
);

worth_query_mutation_binding!(
    pub RevokeAccountAccessMutationBinding for RevokeAccountAuthorization, schema BankSchema, context crate::schema::BankBindingContext,
    identity "bank.operation.revoke-account-authorization.mutation-binding.v1",
    input RevokeAccountAuthorizationInputBinding,
    operation RevokeAccountAuthorizationOperation,
    result AccountAccessResultBinding,
    decision BankInvariantApprovedProposal,
    denial AccountAccessDenialBinding,
    handler identity "bank.operation.revoke-account-authorization.handler.v1",
    program required,
    outputs RevokeAccountAccessOutputs,
    scope AccountIdentity,
    field select_field::<_, _, _, <AccountIdentity as RecordSelection>::Value, _, _>(AccountRecords, Account, Identity, "AccountIdentity"),
    value revoke_scope,
);
