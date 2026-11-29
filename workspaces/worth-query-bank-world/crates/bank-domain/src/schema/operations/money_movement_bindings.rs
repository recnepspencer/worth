use crate::schema::{Account, AccountRecords, Identity, Institution, InstitutionIdentity};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::{
    application_operation::NoApplicationMutationOutputs, worth_query_mutation_binding,
    worth_query_structured_value_binding,
};

use crate::model::{AccountId, InstitutionId, JournalEntryId};
use crate::proposals::{BankInvariantApprovedProposal, BankProposalDenial};

use super::{
    ApplyOpeningFunding, ApplyOpeningFundingInputBinding, Deposit, DepositInputBinding, SendMoney,
    SendMoneyInputBinding, Withdraw, WithdrawInputBinding,
};
use crate::schema::{
    AccountIdentity, ApplyOpeningFundingOperation, BankSchema, DepositOperation,
    InstitutionIdentityField, SendMoneyOperation, SendMoneyOutputs, WithdrawOperation,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MoneyMovementResult {
    pub journal: JournalEntryId,
}

worth_query_structured_value_binding!(
    pub MoneyMovementResultBinding for MoneyMovementResult {
        identity: "bank.operation.money-movement.result.v1"
    }
);

worth_query_structured_value_binding!(
    pub MoneyMovementDenialBinding for BankProposalDenial {
        identity: "bank.operation.money-movement.denial.v1"
    }
);

fn opening_scope(input: &ApplyOpeningFunding) -> InstitutionId {
    input.institution
}

fn deposit_scope(input: &Deposit) -> InstitutionId {
    input.institution
}

fn withdrawal_scope(input: &Withdraw) -> InstitutionId {
    input.institution
}

fn send_scope(input: &SendMoney) -> AccountId {
    input.from
}

macro_rules! institution_movement_binding {
    ($Binding:ident, $Input:ty, $InputBinding:ty, $Operation:ty, $identity:literal, $handler:literal, $scope:ident) => {
        worth_query_mutation_binding!(
            pub $Binding for $Input, schema BankSchema, context crate::schema::BankBindingContext,
            identity $identity,
            input $InputBinding,
            operation $Operation,
            result MoneyMovementResultBinding,
            decision BankInvariantApprovedProposal,
            handler identity $handler,
            program required,
            outputs NoApplicationMutationOutputs,
            scope InstitutionIdentityField,
    field select_field::<_, _, _, <InstitutionIdentityField as RecordSelection>::Value, _, _>(AccountRecords, Institution, InstitutionIdentity, "InstitutionIdentityField"),
            value $scope,
        );
    };
}

institution_movement_binding!(
    ApplyOpeningFundingMutationBinding,
    ApplyOpeningFunding,
    ApplyOpeningFundingInputBinding,
    ApplyOpeningFundingOperation,
    "bank.operation.apply-opening-funding.mutation-binding.v1",
    "bank.operation.apply-opening-funding.handler.v1",
    opening_scope
);
institution_movement_binding!(
    DepositMutationBinding,
    Deposit,
    DepositInputBinding,
    DepositOperation,
    "bank.operation.deposit.mutation-binding.v1",
    "bank.operation.deposit.handler.v1",
    deposit_scope
);
institution_movement_binding!(
    WithdrawMutationBinding,
    Withdraw,
    WithdrawInputBinding,
    WithdrawOperation,
    "bank.operation.withdraw.mutation-binding.v1",
    "bank.operation.withdraw.handler.v1",
    withdrawal_scope
);

worth_query_mutation_binding!(
    pub SendMoneyMutationBinding for SendMoney, schema BankSchema, context crate::schema::BankBindingContext,
    identity "bank.operation.send-money.mutation-binding.v1",
    input SendMoneyInputBinding,
    operation SendMoneyOperation,
    result MoneyMovementResultBinding,
    decision BankInvariantApprovedProposal,
    handler identity "bank.operation.send-money.handler.v1",
    program required,
    outputs SendMoneyOutputs,
    scope AccountIdentity,
    field select_field::<_, _, _, <AccountIdentity as RecordSelection>::Value, _, _>(AccountRecords, Account, Identity, "AccountIdentity"),
    value send_scope,
);
