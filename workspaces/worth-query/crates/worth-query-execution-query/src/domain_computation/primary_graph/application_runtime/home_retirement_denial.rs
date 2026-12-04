//! Home-retirement denial vocabulary.
use worth_query_execution_attempt::facade::home_retirement_denial::WorthQueryAttemptHomeRetirementDenial;
pub use worth_query_execution_contracts::facade::WorthQueryHomeRetirementOwner;
use worth_query_execution_contracts::facade::WorthQueryOperationHomeRetirementDenial;

#[derive(Debug)]
pub enum WorthQueryHomeRetirementDenial {
    RecoveryCustody(worth_query_execution_runtime::facade::WorthQueryRecoveryHandleDenial),
    CorrectionRetention(worth_query_execution_contracts::facade::WorthQueryCorrectionRetentionDenial),
    ManagedCleanup(crate::domain_computation::primary_graph::query_obligations::QueryObligationDenial),
    Resource(crate::domain_computation::primary_graph::application_resource::WorthQueryResourceActionDenial),
    ConditionalClock(worth_runtime_bridge::facade::BridgeManagedTemporalDenialKind),
    ConditionalBinding(worth_runtime_bridge::facade::BridgeConditionalDenialKind),
    CorrectionMaterial(crate::facade::correction_material::QueryCorrectionMaterialDenial),
    CoupledOutputRetention(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial),
    Busy(WorthQueryHomeRetirementOwner),
    Unsupported(WorthQueryHomeRetirementOwner),
    Handler {
        binding: &'static str,
        cause: WorthQueryOperationHomeRetirementDenial,
    },
    NativeAlias(
        worth_relational::facade::change_source::RelationalRuntimeHandleAliasRetirementDenial,
    ),
    NativeObservation(
        worth_relational::facade::change_source::RelationalRetainedObservationRetirementDenial,
    ),
    BridgeBasis(worth_runtime_bridge::facade::RelationalBridgeBasisRetirementDenial),
    CanonicalSubscription(worth_relational::facade::mvcc::PublicationCompanionRetirementDenial),
    Bridge(worth_runtime_bridge::facade::BridgeHomeRetirementDenial),
    Publication(worth_runtime_world::facade::ConsumedPublicationRetirementDenial),
    DispatchCustody(
        worth_query_execution_contracts::facade::QueryDispatchJournalDenial,
    ),
    Execution(worth_execution::WorkCeilingDenial),
}

impl From<WorthQueryAttemptHomeRetirementDenial> for WorthQueryHomeRetirementDenial {
    fn from(value: WorthQueryAttemptHomeRetirementDenial) -> Self {
        use worth_query_execution_attempt::facade::home_retirement_denial::WorthQueryAttemptHomeRetirementDenial as A;
        match value {
            A::RecoveryCustody(cause) => Self::RecoveryCustody(cause),
            A::CorrectionRetention(cause) => Self::CorrectionRetention(cause),
            A::ManagedCleanup(cause) => Self::ManagedCleanup(cause),
            A::ConditionalClock(cause) => Self::ConditionalClock(cause),
            A::ConditionalBinding(cause) => Self::ConditionalBinding(cause),
            A::CorrectionMaterial(cause) => Self::CorrectionMaterial(cause),
            A::Busy(owner) => Self::Busy(owner),
            A::Unsupported(owner) => Self::Unsupported(owner),
            A::Handler { binding, cause } => Self::Handler { binding, cause },
            A::NativeAlias(cause) => Self::NativeAlias(cause),
            A::NativeObservation(cause) => Self::NativeObservation(cause),
            A::BridgeBasis(cause) => Self::BridgeBasis(cause),
            A::CanonicalSubscription(cause) => Self::CanonicalSubscription(cause),
            A::Bridge(cause) => Self::Bridge(cause),
            A::Publication(cause) => Self::Publication(cause),
            A::DispatchCustody(cause) => Self::DispatchCustody(cause),
            A::Execution(cause) => Self::Execution(cause),
        }
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryHomeRetirementDenial, "query.home_retirement", "Query could not retire the Home.",
    match {
        Self::Execution(cause) => (from cause),
        Self::Publication(cause) => (from cause),
        Self::Bridge(cause) => (from cause),
        Self::Busy(_)
        | Self::CanonicalSubscription(CompanionDenial::Registration(
            RegistrationStop::PublicationPending | RegistrationStop::HeadCellPublicationContended,
        )) => (Unavailable, Retry(RetryHint::AfterBackoff)),
        Self::NativeAlias(AliasDenial::Execution(cause))
        | Self::CanonicalSubscription(CompanionDenial::Execution(cause)) => (from cause),
        Self::NativeAlias(_) | Self::NativeObservation(_) | Self::CanonicalSubscription(_)
        | Self::BridgeBasis(_) => (Unavailable, Escalate),
        Self::Unsupported(_) => (InvalidInput),
        Self::CoupledOutputRetention(_) => (Unavailable),
        Self::ManagedCleanup(_) | Self::RecoveryCustody(_) | Self::CorrectionRetention(_) | Self::Resource(_) | Self::ConditionalClock(_) | Self::ConditionalBinding(_) | Self::CorrectionMaterial(_) | Self::DispatchCustody(_) => (Unavailable),
        Self::Handler{..} => (Defect),
    }
);

use worth_execution::report::{
    Disposition::{Escalate, Retry},
    RetryHint,
};
use worth_relational::facade::{
    change_source::RelationalRuntimeHandleAliasRetirementDenial as AliasDenial,
    mvcc::{
        PublicationCompanionRegistrationStop as RegistrationStop,
        PublicationCompanionRetirementDenial as CompanionDenial,
    },
};
