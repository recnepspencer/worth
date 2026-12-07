//! Query lane failures retain their original typed owners.
pub use worth_query_host::facade::primary_graph::WorthQueryOutputDemandDenialKind;

pub use worth_query_host::facade::admission::application_query::WorthQueryApplicationQueryParameterDenialKind;
pub use worth_query_host::facade::domain::{
    WorthQueryApplicationCapabilityInstallationDenialKind,
    WorthQueryApplicationQueryInstallationDenialKind,
};
pub use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationContinuationDenialKind, WorthQueryApplicationLiveOpenDenialKind,
    WorthQueryApplicationOneShotDenialKind, WorthQueryApplicationProjectionDenialKind,
    WorthQueryApplicationQueryAdmissionDenialKind,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BankApplicationPreviewSessionDenialKind {
    Cancelled,
    DeadlineExceeded,
}

use worth_query_host::facade::application_entry::{
    WorthQueryApplicationHistorySelectionDenial, WorthQueryApplicationLiveOpenRequestDenial,
    WorthQueryApplicationRequestQueryDenial,
};
use worth_query_host::facade::domain::{
    WorthQueryApplicationCapabilityInstallationDenial,
    WorthQueryApplicationQueryInstallationDenial, WorthQueryApplicationQueryLimitDenial,
};
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationContinuationDenial, WorthQueryApplicationLiveOpenDenial,
    WorthQueryApplicationOneShotDenial, WorthQueryApplicationQueryAdmissionDenial,
    WorthQueryEntityResolutionDenial, WorthQueryOperationAuthorizationDenial,
    WorthQueryOutputDemandDenial, WorthQueryPrincipalResolutionDenialKind,
    WorthQueryProductBranchAdmissionDenial,
};

use crate::BankAuthorizationDenial;
#[derive(Debug)]
pub enum BankApplicationQueryDenial {
    ExecutionRequest(
        worth_query_host::facade::application_contribution::WorthQueryAdvancementDenial,
    ),
    InputPreparation(
        worth_query_decl::facade::application_query::ApplicationQueryInputPreparationDenial,
    ),
    RequestMode,
    LiveRetainedBasis,
    LiveForeignRuntime,
    LiveControls(worth_query_host::facade::primary_graph::WorthQueryApplicationLiveControlDenial),
    Installation(WorthQueryApplicationQueryInstallationDenialKind),
    CapabilityInstallation(WorthQueryApplicationCapabilityInstallationDenialKind),
    CapabilityAdmission(BankAuthorizationDenial),
    ScopeResolution(Box<WorthQueryEntityResolutionDenial>),
    PrincipalResolution(WorthQueryPrincipalResolutionDenialKind),
    Limit(WorthQueryApplicationQueryLimitDenial),
    ProductSelection(WorthQueryProductBranchAdmissionDenial),
    HistoricalCommitUnavailable,
    OriginalPublicationAncestry(Box<WorthQueryApplicationHistorySelectionDenial>),
    PreviewSession(BankApplicationPreviewSessionDenialKind),
    Admission(WorthQueryApplicationQueryAdmissionDenial),
    Execution(WorthQueryApplicationOneShotDenial),
    OutputSettlement(WorthQueryOutputDemandDenialKind),
    ManagedIndex(Box<worth_query_host::facade::primary_graph::WorthQueryManagedIndexDenial>),
    ContinuationExecution(Box<WorthQueryApplicationContinuationDenial>),
    LiveOpen(Box<WorthQueryApplicationLiveOpenDenial>),
}

impl BankApplicationQueryDenial {
    fn from_execution_request(
        cause: worth_query_host::facade::application_contribution::WorthQueryAdvancementDenial,
    ) -> Self {
        Self::ExecutionRequest(cause)
    }

    pub(crate) fn from_history_selection(
        denial: WorthQueryApplicationHistorySelectionDenial,
    ) -> Self {
        match denial {
            WorthQueryApplicationHistorySelectionDenial::ProductSelection(denial) => {
                Self::from_product_selection(denial)
            }
            WorthQueryApplicationHistorySelectionDenial::CommitUnavailable => {
                Self::HistoricalCommitUnavailable
            }
            denial
            @ WorthQueryApplicationHistorySelectionDenial::OriginalPublicationAncestry(_) => {
                Self::OriginalPublicationAncestry(Box::new(denial))
            }
        }
    }

    pub(crate) fn from_live_request_open(
        denial: WorthQueryApplicationLiveOpenRequestDenial,
    ) -> Self {
        match denial {
            WorthQueryApplicationLiveOpenRequestDenial::ExecutionRequest(cause) => {
                Self::from_execution_request(cause)
            }
            WorthQueryApplicationLiveOpenRequestDenial::InputPreparation(denial) => {
                Self::InputPreparation(denial)
            }
            WorthQueryApplicationLiveOpenRequestDenial::RetainedBasis => Self::LiveRetainedBasis,
            WorthQueryApplicationLiveOpenRequestDenial::ForeignRuntime => Self::LiveForeignRuntime,
            WorthQueryApplicationLiveOpenRequestDenial::BindingInstallation(denial) => {
                Self::from_installation(denial)
            }
            WorthQueryApplicationLiveOpenRequestDenial::CapabilityInstallation(denial) => {
                Self::from_capability_installation(denial)
            }
            WorthQueryApplicationLiveOpenRequestDenial::CapabilityAdmission(denial) => {
                Self::from_capability_admission(denial)
            }
            WorthQueryApplicationLiveOpenRequestDenial::Limit(denial) => Self::Limit(denial),
            WorthQueryApplicationLiveOpenRequestDenial::ProductSelection(denial) => {
                Self::from_product_selection(denial)
            }
            WorthQueryApplicationLiveOpenRequestDenial::PrincipalResolution(denial) => {
                Self::PrincipalResolution(denial.kind())
            }
            WorthQueryApplicationLiveOpenRequestDenial::ScopeResolution(denial) => {
                Self::from_scope_resolution(denial)
            }
            WorthQueryApplicationLiveOpenRequestDenial::Controls(denial) => {
                Self::LiveControls(denial)
            }
            WorthQueryApplicationLiveOpenRequestDenial::Open(denial) => {
                Self::from_live_open(denial)
            }
        }
    }
    /// Projects an ordinary or correction-disclosure query through the same Bank causes.
    pub fn from_request_query(denial: WorthQueryApplicationRequestQueryDenial) -> Self {
        match denial {
            WorthQueryApplicationRequestQueryDenial::ExecutionRequest(cause) => {
                Self::from_execution_request(cause)
            }
            WorthQueryApplicationRequestQueryDenial::InputPreparation(denial) => {
                Self::InputPreparation(denial)
            }
            WorthQueryApplicationRequestQueryDenial::ProductSelection(denial) => {
                Self::from_product_selection(denial)
            }
            WorthQueryApplicationRequestQueryDenial::BindingInstallation(denial) => {
                Self::from_installation(denial)
            }
            WorthQueryApplicationRequestQueryDenial::Limit(denial) => Self::Limit(denial),
            WorthQueryApplicationRequestQueryDenial::PrincipalResolution(denial) => {
                Self::PrincipalResolution(denial.kind())
            }
            WorthQueryApplicationRequestQueryDenial::ScopeResolution(denial) => {
                Self::from_scope_resolution(denial)
            }
            WorthQueryApplicationRequestQueryDenial::Admission(denial) => {
                Self::from_admission(denial)
            }
            WorthQueryApplicationRequestQueryDenial::Execution(denial) => {
                Self::from_execution(denial)
            }
            WorthQueryApplicationRequestQueryDenial::ContinuationExecution(denial) => {
                Self::from_continuation_execution(denial)
            }
            WorthQueryApplicationRequestQueryDenial::ManagedIndex(cause) => {
                Self::ManagedIndex(Box::new(cause))
            }
            WorthQueryApplicationRequestQueryDenial::RequestMode => Self::RequestMode,
            WorthQueryApplicationRequestQueryDenial::CapabilityInstallation(denial) => {
                Self::from_capability_installation(denial)
            }
            WorthQueryApplicationRequestQueryDenial::CapabilityAdmission(denial) => {
                Self::from_capability_admission(denial)
            }
            WorthQueryApplicationRequestQueryDenial::OutputSettlement(denial) => {
                Self::from_output_settlement(denial)
            }
        }
    }

    pub(crate) fn from_installation(denial: WorthQueryApplicationQueryInstallationDenial) -> Self {
        Self::Installation(denial.kind())
    }

    pub(crate) fn from_capability_installation(
        denial: WorthQueryApplicationCapabilityInstallationDenial,
    ) -> Self {
        Self::CapabilityInstallation(denial.kind())
    }

    pub(crate) fn from_capability_admission(
        denial: WorthQueryOperationAuthorizationDenial,
    ) -> Self {
        Self::CapabilityAdmission(BankAuthorizationDenial::from_query(denial))
    }

    pub(crate) fn from_scope_resolution(denial: WorthQueryEntityResolutionDenial) -> Self {
        Self::ScopeResolution(Box::new(denial))
    }

    pub(crate) fn from_product_selection(denial: WorthQueryProductBranchAdmissionDenial) -> Self {
        Self::ProductSelection(denial)
    }

    pub(crate) fn from_admission(denial: WorthQueryApplicationQueryAdmissionDenial) -> Self {
        Self::Admission(denial)
    }

    pub(crate) fn from_execution(denial: WorthQueryApplicationOneShotDenial) -> Self {
        Self::Execution(denial)
    }

    fn from_output_settlement(denial: WorthQueryOutputDemandDenial) -> Self {
        Self::OutputSettlement(denial.kind())
    }

    pub(crate) fn from_continuation_execution(
        denial: WorthQueryApplicationContinuationDenial,
    ) -> Self {
        Self::ContinuationExecution(Box::new(denial))
    }

    /// Adapt the original owned live admission refusal through the Bank cause mapping.
    pub fn from_live_open(denial: WorthQueryApplicationLiveOpenDenial) -> Self {
        Self::LiveOpen(Box::new(denial))
    }
}
