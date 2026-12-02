use worth_query_decl::facade::application_schema::{
    ApplicationOperationDefinition, ApplicationOperationRef, ApplicationSchemaDeclarationBuilder,
};

use crate::authorization::{
    install_payment_ability_policies, ApproveBusinessFunds, InitiateBusinessFunds,
    SendPersonalFunds, ViewPayment,
};

use super::super::{
    approved_payment_aftermath::approved_payment_definition,
    decision_read_manifest::install_payment_decision_reads,
    governance::{AccountActivityEffect, DistinctApproverPolicy},
    install_approved_business_payment_authority, install_approved_payment_assessment,
    install_payment_approval_grant_minting, install_rejected_payment_assessment,
    non_negative_balance::BankNonNegativeBalance,
    operations::*,
    posting_integrity::BankPostingIntegrity,
    precondition_manifest::install_payment_preconditions,
    program_manifest::{install_money_programs, install_payment_program},
    single_reversal::BankSingleReversal,
    ApprovedBusinessPaymentAdvanceBinding, ApprovedBusinessPaymentAdvanceOperation,
    ApprovedBusinessPaymentApprovalBinding, ApprovedBusinessPaymentApprovalOperation,
    ApprovedBusinessPaymentAuthoringBinding, ApprovedBusinessPaymentAuthoringOperation,
    ApprovedBusinessPaymentInstanceStartBinding, ApprovedBusinessPaymentInstanceStartOperation,
    ApprovedPaymentSettlementEffect, BankSchema,
};

use worth_query_decl::facade::application_schema::{fragment::*, *};
pub struct BankPayments;
impl ApplicationSchemaContribution<BankSchema> for BankPayments {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("worth.bank.payments.v1");
    type Members = (crate::schema::PaymentRecords, Contracts);
}
impl BankPayments {
    pub const fn reference() -> ApplicationSchemaContributionRef<BankSchema, Self> {
        ApplicationSchemaContributionRef::from_contribution()
    }
}
pub struct Contracts;
impl Registration<BankSchema> for Contracts {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<BankSchema>, ApplicationSchemaDeclarationDenial>
    {
        Ok({
            let schema = install_payment_members(schema)
                .ability(ViewPayment::reference())
                .ability(SendPersonalFunds::reference())
                .ability(InitiateBusinessFunds::reference())
                .ability(ApproveBusinessFunds::reference())
                .declared_operation(without_external_effect_or_aftermath(
                    ApplyOpeningFundingOperation::reference(),
                ))
                .application_mutation_binding::<ApplyOpeningFundingMutationBinding>()
                .declared_operation(without_external_effect_or_aftermath(
                    DepositOperation::reference(),
                ))
                .application_mutation_binding::<DepositMutationBinding>()
                .declared_operation(without_external_effect_or_aftermath(
                    WithdrawOperation::reference(),
                ))
                .application_mutation_binding::<WithdrawMutationBinding>()
                .declared_operation(
                    SendMoneyOperation::reference()
                        .definition()
                        .no_external_effect()
                        .no_aftermath()
                        .finish(),
                )
                .application_mutation_binding::<SendMoneyMutationBinding>()
                .declared_operation(approved_payment_definition())
                .application_mutation_binding::<ApprovePaymentMutationBinding>()
                .declared_operation(without_external_effect_or_aftermath(
                    InitiateBusinessPaymentOperation::reference(),
                ))
                .operation(without_external_effect_or_aftermath(
                    ApprovedBusinessPaymentAuthoringOperation::reference(),
                ))
                .application_mutation_binding::<ApprovedBusinessPaymentAuthoringBinding>()
                .operation(without_external_effect_or_aftermath(
                    ApprovedBusinessPaymentApprovalOperation::reference(),
                ))
                .application_mutation_binding::<ApprovedBusinessPaymentApprovalBinding>()
                .operation(without_external_effect_or_aftermath(
                    ApprovedBusinessPaymentInstanceStartOperation::reference(),
                ))
                .application_mutation_binding::<ApprovedBusinessPaymentInstanceStartBinding>()
                .operation(without_external_effect_or_aftermath(
                    ApprovedBusinessPaymentAdvanceOperation::reference(),
                ))
                .application_mutation_binding::<ApprovedBusinessPaymentAdvanceBinding>()
                .declared_operation(without_external_effect_or_aftermath(
                    RejectPaymentOperation::reference(),
                ))
                .declared_operation(without_external_effect_or_aftermath(
                    ReverseJournalOperation::reference(),
                ))
                .application_mutation_binding::<ReverseJournalMutationBinding>();
            let schema = install_approved_business_payment_authority(schema);
            let schema = install_approved_payment_assessment(schema);
            let schema = install_rejected_payment_assessment(schema);
            let schema = install_money_programs(schema);
            let schema = install_payment_program(schema);
            let schema = install_payment_approval_grant_minting(schema);
            let schema = install_payment_preconditions(schema);
            let schema = install_payment_decision_reads(schema)
                .invariant(BankPostingIntegrity::definition())
                .invariant(BankSingleReversal::definition())
                .invariant(BankNonNegativeBalance::definition())
                .policy(DistinctApproverPolicy::reference())
                .effect(AccountActivityEffect::reference())
                .effect(ApprovedPaymentSettlementEffect::reference())
                .application_query(crate::queries::payment_detail_definition())
                .application_mutation_binding::<InitiateBusinessPaymentMutationBinding>()
                .application_mutation_binding::<RejectPaymentMutationBinding>()
                .application_query_binding::<crate::queries::PaymentDetailQueryBinding>()
                .application_query(crate::queries::payment_amount_definition())
                .application_query_binding::<crate::queries::PaymentAmountQueryBinding>()
                .application_query(crate::queries::pending_payments_definition())
                .application_query_binding::<crate::queries::PendingPaymentsQueryBinding>();
            install_payment_ability_policies(schema)
        })
    }
}

fn install_payment_members(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    schema
}

fn without_external_effect_or_aftermath<Operation, Input>(
    operation: ApplicationOperationRef<BankSchema, Operation, Input>,
) -> ApplicationOperationDefinition<BankSchema, Operation, Input> {
    operation
        .definition()
        .no_external_effect()
        .no_aftermath()
        .finish()
}
