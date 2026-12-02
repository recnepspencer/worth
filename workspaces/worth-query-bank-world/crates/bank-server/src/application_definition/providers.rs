use bank_domain::schema::{
    ApplyOpeningFundingMutationBinding, ApprovePaymentMutationBinding,
    ApprovedPaymentAssessmentBinding, ApprovedPaymentAssessmentProducer,
    ApprovedPaymentAssessmentProvider, ApprovedPaymentAssessmentReadiness, BankAccounts,
    BankEstate, BankNonNegativeBalance, BankPayments, BankPostingIntegrity, BankSchema,
    BankSingleReversal, CreateBusinessAccountMutationBinding, CreatePersonalAccountMutationBinding,
    DepositMutationBinding, DisburseEstateMutationBinding, FreezeEstateAccountMutationBinding,
    GrantAccountAccessMutationBinding, InitiateBusinessPaymentMutationBinding,
    NotifyEstateDeathMutationBinding, OpenEstateCaseMutationBinding,
    RecognizeEstateExecutorMutationBinding, RejectPaymentMutationBinding,
    RejectedPaymentAssessmentBinding, RejectedPaymentAssessmentProducer,
    RejectedPaymentAssessmentProvider, RejectedPaymentAssessmentReadiness,
    ReleaseEstateMutationBinding, RetransmitEstateDeathNoticeMutationBinding,
    ReverseJournalMutationBinding, RevokeAccountAccessMutationBinding, SendMoneyMutationBinding,
    VerifyDeathNoticeBinding, WithdrawMutationBinding,
};
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryApplicationContribution, WorthQueryApplicationContributionContracts,
        WorthQueryApplicationContributionSetup,
    },
    declaration::application_schema::{
        ApplicationInvariantExecutionPoint, ApplicationInvariantMarkerIdentity,
        ApplicationSchemaContribution, ApplicationSchemaContributionIdentity,
    },
    primary_graph::WorthQueryPrimaryGraphInstallationDenial,
};

use crate::mutation_handlers::{
    ApplyOpeningFundingHandler, ApprovePaymentHandler, ApprovedPaymentAssessmentHandler,
    CreateBusinessAccountHandler, CreatePersonalAccountHandler, DepositHandler,
    DisburseEstateHandler, FreezeEstateAccountHandler, GrantAccountAccessHandler,
    InitiateBusinessPaymentHandler, NotifyEstateDeathHandler, OpenEstateCaseHandler,
    RecognizeEstateExecutorHandler, RejectPaymentHandler, RejectedPaymentAssessmentHandler,
    ReleaseEstateHandler, RetransmitEstateDeathNoticeHandler, ReverseJournalHandler,
    RevokeAccountAccessHandler, SendMoneyHandler, WithdrawHandler,
};

pub struct BankAccountsProvider;
impl ApplicationSchemaContribution<BankSchema> for BankAccountsProvider {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        <BankAccounts as ApplicationSchemaContribution<BankSchema>>::IDENTITY;
    type Members = <BankAccounts as ApplicationSchemaContribution<BankSchema>>::Members;
}
pub struct BankPaymentsProvider;
impl ApplicationSchemaContribution<BankSchema> for BankPaymentsProvider {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        <BankPayments as ApplicationSchemaContribution<BankSchema>>::IDENTITY;
    type Members = <BankPayments as ApplicationSchemaContribution<BankSchema>>::Members;
}
pub struct BankEstateProvider;
impl ApplicationSchemaContribution<BankSchema> for BankEstateProvider {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        <BankEstate as ApplicationSchemaContribution<BankSchema>>::IDENTITY;
    type Members = <BankEstate as ApplicationSchemaContribution<BankSchema>>::Members;
}
impl WorthQueryApplicationContribution<BankSchema> for BankAccountsProvider {
    type Configuration = std::sync::Arc<super::current_accounts::AccountIndexWork>;

    fn configure(
        observations: Self::Configuration,
        setup: &mut WorthQueryApplicationContributionSetup<'_, BankSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.managed_index::<bank_domain::queries::CurrentAccountsIndex, _>(
            super::current_accounts::Provider(observations),
        )?;
        setup.handler::<bank_domain::schema::ProgramDeploymentRevocationBinding, _>(
            crate::mutation_handlers::ProgramDeploymentRevocationHandler,
        )?;
        setup.handler::<CreatePersonalAccountMutationBinding, _>(CreatePersonalAccountHandler)?;
        setup.handler::<CreateBusinessAccountMutationBinding, _>(CreateBusinessAccountHandler)?;
        setup.handler::<GrantAccountAccessMutationBinding, _>(GrantAccountAccessHandler)?;
        setup.handler::<RevokeAccountAccessMutationBinding, _>(RevokeAccountAccessHandler)
    }
}

impl WorthQueryApplicationContribution<BankSchema> for BankPaymentsProvider {
    type Configuration = ();

    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<BankSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        contracts.producer::<ApprovedPaymentAssessmentProducer>()?;
        contracts.conditional::<ApprovedPaymentAssessmentReadiness>()?;
        contracts.producer::<RejectedPaymentAssessmentProducer>()?;
        contracts.conditional::<RejectedPaymentAssessmentReadiness>()?;
        Ok(())
    }

    fn configure(
        (): Self::Configuration,
        setup: &mut WorthQueryApplicationContributionSetup<'_, BankSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.invariant(
            BankPostingIntegrity::reference(),
            ApplicationInvariantExecutionPoint::CommitBoundary,
            super::posting_integrity::resolve_rule,
        )?;
        setup.invariant(
            BankSingleReversal::reference(),
            ApplicationInvariantExecutionPoint::CommitBoundary,
            super::single_reversal::resolve_rule,
        )?;
        setup.invariant(
            BankNonNegativeBalance::reference(),
            ApplicationInvariantExecutionPoint::CommitBoundary,
            super::non_negative_balance::resolve_rule,
        )?;
        setup.handler::<ApplyOpeningFundingMutationBinding, _>(ApplyOpeningFundingHandler)?;
        setup.handler::<DepositMutationBinding, _>(DepositHandler)?;
        setup.handler::<WithdrawMutationBinding, _>(WithdrawHandler)?;
        setup.handler::<SendMoneyMutationBinding, _>(SendMoneyHandler)?;
        setup
            .handler::<InitiateBusinessPaymentMutationBinding, _>(InitiateBusinessPaymentHandler)?;
        setup.handler::<ApprovedPaymentAssessmentBinding, _>(ApprovedPaymentAssessmentHandler)?;
        setup.producer::<ApprovedPaymentAssessmentProducer>(ApprovedPaymentAssessmentProvider)?;
        setup.conditional::<ApprovedPaymentAssessmentReadiness>(())?;
        setup.handler::<RejectedPaymentAssessmentBinding, _>(RejectedPaymentAssessmentHandler)?;
        setup.producer::<RejectedPaymentAssessmentProducer>(RejectedPaymentAssessmentProvider)?;
        setup.conditional::<RejectedPaymentAssessmentReadiness>(())?;
        setup.handler::<ApprovePaymentMutationBinding, _>(ApprovePaymentHandler)?;
        setup.handler::<RejectPaymentMutationBinding, _>(RejectPaymentHandler)?;
        setup.handler::<ReverseJournalMutationBinding, _>(ReverseJournalHandler)
    }
}

impl WorthQueryApplicationContribution<BankSchema> for BankEstateProvider {
    type Configuration = ();

    fn configure(
        (): Self::Configuration,
        setup: &mut WorthQueryApplicationContributionSetup<'_, BankSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.handler::<NotifyEstateDeathMutationBinding, _>(NotifyEstateDeathHandler)?;
        setup.handler::<VerifyDeathNoticeBinding, _>(
            crate::inbound_completion::VerifyDeathNoticeHandler,
        )?;
        setup.handler::<RetransmitEstateDeathNoticeMutationBinding, _>(
            RetransmitEstateDeathNoticeHandler,
        )?;
        setup.handler::<FreezeEstateAccountMutationBinding, _>(FreezeEstateAccountHandler)?;
        setup.handler::<OpenEstateCaseMutationBinding, _>(OpenEstateCaseHandler)?;
        setup
            .handler::<RecognizeEstateExecutorMutationBinding, _>(RecognizeEstateExecutorHandler)?;
        setup.handler::<ReleaseEstateMutationBinding, _>(ReleaseEstateHandler)?;
        setup.handler::<DisburseEstateMutationBinding, _>(DisburseEstateHandler)
    }
}
