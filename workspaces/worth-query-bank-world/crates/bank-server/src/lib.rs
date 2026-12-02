#![recursion_limit = "256"]
#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Authoritative bank runtime composition.
//!
//! Transport and Authentik protocol details belong to downstream adapters.

#![forbid(unsafe_code)]

#[cfg(test)]
#[path = "../../../../../scripts/test_cost/setup_observation.rs"]
mod setup_observation;

mod application_definition;
mod application_query;
mod approval_authentication;
mod authenticated_principal;
mod authentication_boundary;
mod bank_projection;
mod branching;
mod committed_dispatch_outbox;
mod error;
#[cfg(test)]
mod estate_capability_admission;
mod estate_progression;
mod external_effect_transport;
mod graph_bootstrap;
mod identity_runtime;
mod inbound_completion;
mod mutation_handlers;
mod operation_admission;
mod operation_commit;
mod ordinary;
mod principal_seed;
mod program_adoption;
mod program_deployment_grant_seed;
mod program_deployment_revocation;
mod world_seed;

pub use application_definition::{
    approved_business_payment_definition, ApprovedBusinessPaymentDefinitionDenial, BankApplication,
    BankApplicationP1, BankApplicationP2, BankAssessedPaymentsApplication, DepositAction,
    DepositDelivery, OpeningFundingAction, OpeningFundingDelivery, PostingIntegrityRefusal,
    PostingIntegrityRefusalBinding, RejectedPaymentAssessmentAction, RejectedPaymentAssessmentRoot,
    ReverseJournalAction, ReverseJournalDelivery, SendMoneyAction, SendMoneyDelivery,
    WithdrawalAction, WithdrawalDelivery, ACCOUNTING_REVISION_MISMATCH, ACCOUNT_OVERDRAWN,
    APPROVAL_LIMIT, APPROVAL_LIMIT_OPERAND, JOURNAL_REVERSED_TWICE,
};
pub use application_query::{
    BankAccountActivityContinuation, BankAccountActivityHistoricalResult,
    BankAccountActivityLiveLease, BankAccountActivityLiveOutcome, BankAccountActivityLiveUpdate,
    BankAccountActivityPageResult, BankAccountActivityQueryResult, BankAccountActivityRequest,
    BankAccountActivityRequestForPrincipal, BankAdmittedEstateEmergencyAccessActivityContinuation,
    BankAdmittedEstateEmergencyAccessActivityHistorical,
    BankAdmittedEstateEmergencyAccessActivityPreview,
    BankAdmittedEstateEmergencyAccountDetailsHistorical,
    BankAdmittedEstateEmergencyAccountDetailsPreview, BankApplicationLiveCauseDenial,
    BankApplicationLiveCloseOutcome, BankApplicationLiveOverflow,
    BankApplicationLiveProjectionDenial, BankApplicationPreviewSessionDenialKind,
    BankApplicationQueryDenial, BankEstateEmergencyAccessActivityContinuation,
    BankEstateEmergencyAccessActivityLiveLease, BankEstateEmergencyAccessActivityLiveOutcome,
    BankEstateEmergencyAccessActivityLiveUpdate, BankEstateEmergencyAccessActivityPageResult,
    BankEstateEmergencyAccessActivityResult, BankEstateEmergencyAccountDetailsResult,
    BankPreviewSession, BankPreviewSessionDiscardReceipt,
    WorthQueryApplicationCapabilityInstallationDenialKind,
    WorthQueryApplicationContinuationDenialKind, WorthQueryApplicationLiveOpenDenialKind,
    WorthQueryApplicationOneShotDenialKind, WorthQueryApplicationProjectionDenialKind,
    WorthQueryApplicationQueryAdmissionDenialKind,
    WorthQueryApplicationQueryInstallationDenialKind,
    WorthQueryApplicationQueryParameterDenialKind, WorthQueryOutputDemandDenialKind,
};
pub use approval_authentication::{
    install_approval_authentication, BankApprovalAuthenticationConfiguration,
    BankApprovalAuthenticationOwner, BankApprovalCredential, BankApprovalVerifier,
};
pub use approved_payment_workflow::{
    BankApprovedPaymentApplyOutcome, BankApprovedPaymentAssessment,
    BankApprovedPaymentAssessmentDemand, BankApprovedPaymentAssessmentProgress,
    BankApprovedPaymentCancellation, BankApprovedPaymentPerformedOperation,
    BankApprovedPaymentPreparedRecovery, BankApprovedPaymentWorkflow,
    BankApprovedPaymentWorkflowError, BankPaymentAssessmentSettlement,
};
pub use authenticated_principal::BankAuthenticatedPrincipal;
pub use authentication_boundary::BankAuthenticationBoundary;
pub use bank_projection::{BankProjectionDenial, WorthQueryInvariantAggregateDenial};
pub use branching::{
    branch_authorization_for, disclosed_accounts, fork_authorization_for,
    serving_ledger_protection, BankBranchingUnavailable, LEDGER_INSTITUTION,
};
pub use committed_dispatch_outbox::{
    BankCommittedDispatchOutboxObservation, WorthQueryCommittedDispatchOutboxReadDenial,
    WorthQueryDurableDispatchRecordDenial, WorthQueryExternalDispatchAttemptDenial,
};
pub use error::{
    BankAuthenticationBoundaryBuildError, BankIdentityRuntimeBuildError,
    BankPrincipalAdmissionError, BankWorldSeedDenial,
};
pub use estate_progression::{
    BankApprovedEstateElevation, BankCapabilityDelegationProjectionDenial,
    BankCapabilityRevocationProjectionDenial, BankCommitRecoveryHandle,
    BankDeathNotificationProjectionDenial, BankDelegationCaptureFailure, BankDelegationCommand,
    BankDelegationPreparation, BankEstateCaseOpeningProjectionDenial,
    BankEstateDisbursementProjectionDenial, BankEstateElevationApprovalOutcome,
    BankEstateElevationCloseOutcome, BankEstateElevationClosureKind,
    BankEstateElevationRequestOutcome, BankEstateFreezeProjectionDenial,
    BankEstateLifecycleProjectionDenial, BankEstateMandatoryReview,
    BankEstateMandatoryReviewOutcome, BankEstateOperationProjectionDenial,
    BankEstateProgressionDenial, BankEstateReleaseProjectionDenial,
    BankExecutorRecognitionProjectionDenial, BankRecoveryClaimStatus, BankRecoveryDisposalDenial,
    BankRecoveryDisposalReceipt, BankRecoveryDurability, BankRecoveryExpiryDecision,
    BankRecoveryExpiryEvaluation, BankRecoveryIdempotencyResolution, BankRecoveryInspection,
    BankRecoveryPosture, BankRecoverySafeRetryDenial, BankRecoverySafeRetryReceipt,
    BankRecoverySupportTruth, BankRecoveryTransitionDenial, BankRecoveryTransitionReceipt,
    BankRequestedEstateElevation, BankReviewedEstateElevation, BankRevocationCaptureFailure,
    BankRevocationCommand, BankRevocationPreparation, WorthQueryInvariantDecisionPlanDenial,
    WorthQueryRecoveryHandleDenial, WorthQueryRecoveryHandleDenialKind,
};
pub use external_effect_transport::BankExternalEffectTransportDenial;
pub use identity_runtime::{
    bank_application_home, bank_assessed_payments_home, install_payment_workflow_spec,
    open_bank_application_home, open_bank_application_home_with_transport,
    BankApplicationHomeRequest, BankAuthenticationConfiguration, BankHomeOpenRefused,
    BankHomeRuntime, BankIdentityRuntime, BankIdentityRuntimeWorkflowBinding, BankWorkflowHome,
};
pub use inbound_completion::{
    BankEstateRailCompletionInstallationDenial, BankEstateRailCompletionRoute,
    BankPaymentRailCompletionRoute,
};
pub use mutation_handlers::{DisburseEstateHandler, SendMoneyHandler};
pub use operation_commit::{
    BankClosedCapabilityCommand, BankClosedSourceCompletion, BankCommitCanonicalWorkEvidence,
    BankCommitCanonicalWorkPhases, BankCommitReceipt, BankCommitRecoveryKind,
    BankMutationCommitOutcome, BankProviderFailureKind, BankProviderFailureStage,
    BankUnresolvedCommitEvidence, WorthQueryApplicationAttemptDenialKind,
    WorthQueryApplicationCommitDenialKind, WorthQueryApplicationCommitDenialStage,
};
pub use ordinary::{
    mutations, queries, BankAuthorizationDenial, BankMutation, BankMutationControls,
    BankMutationForPrincipal, BankMutationPreconditionDenial, BankOperationConstructionRefusal,
    BankPaymentContinuationDenial, BankPendingPaymentContinuation, BankQuery,
    BankQueryForPrincipal, BankReadControlDenial, BankReadControls, BankReadyMutation,
    BankReadyQuery, BankRejectPendingPayment, WorthQueryApplicationOperationInstallationDenialKind,
    WorthQueryOperationAuthorizationDenialKind,
};
pub use principal_seed::BankPrincipalSeed;
pub use program_adoption::{BankProgramAdoptionPreparationDenial, BankProgramInspectionDenial};
pub use program_deployment_grant_seed::{
    BankProgramDeploymentGrantSeed, BankProgramDeploymentGrantSeedDenial,
};
pub use world_seed::{BankBusinessOwnerSeed, BankEmployeeAssignmentSeed, BankWorldSeed};
mod approved_payment_workflow;

#[cfg(test)]
mod test_host_policy;
#[cfg(test)]
extern crate self as bank_server;
#[cfg(test)]
#[allow(
    dead_code,
    reason = "shared integration fixture support is reused by the workflow request proof"
)]
#[path = "../../worth-query-bank-testkit-server/src/support/mod.rs"]
mod support;

pub use application_definition::{
    AccountAccessGrantAction, AccountAccessGrantDelivery, AccountAccessRevocationAction,
    AccountAccessRevocationDelivery, BusinessAccountCreationAction,
    BusinessAccountCreationDelivery, PaymentInitiationAction, PaymentInitiationDelivery,
    PaymentRejectionAction, PaymentRejectionDelivery, PersonalAccountCreationAction,
    PersonalAccountCreationDelivery,
};

pub use application_definition::{
    DeathNoticeRetransmissionAction, DeathNoticeRetransmissionDelivery, DeathNotificationAction,
    DeathNotificationDelivery, EstateAccountFreezeAction, EstateAccountFreezeDelivery,
    EstateCaseOpeningAction, EstateCaseOpeningDelivery, EstateDisbursementAction,
    EstateDisbursementDelivery, EstateReleaseAction, EstateReleaseDelivery,
    ExecutorRecognitionAction, ExecutorRecognitionDelivery, ProgramDeploymentRevocationAction,
    ProgramDeploymentRevocationDelivery,
};

pub use operation_commit::{BankManagedCleanup, BankReleasedManagedCleanup};

pub use application_definition::ApprovedPaymentEffectAction;
pub use approved_payment_workflow::BankAdvancedApprovedPaymentWorkflow;

pub use approved_payment_workflow::BankCompletedApprovedPayment;
