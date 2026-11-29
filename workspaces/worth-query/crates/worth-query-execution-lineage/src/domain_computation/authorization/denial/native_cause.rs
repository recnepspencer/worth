//! Typed failures at Query's authorization dependencies.
use super::{AuthorizationRefusal, WorthQueryOperationAuthorizationDenial as Denial};
use crate::domain_computation::runtime_time::WorthQueryRuntimeTimeDenial;
use std::{error::Error, fmt, sync::Arc};
use worth_execution::ChargedBytes;
use worth_query_admission::facade::graph_obligation::{
    WorthQueryGraphObligationSelectionDenial, WorthQueryGraphWorkAdmissionDenial,
};
use worth_query_declaration::facade::application_schema::{
    ApplicationValueEncodeDenial, ApplicationValueValidationDenial,
};
use worth_query_installation::facade::WorthQueryApplicationOperationInstallationDenial;
use worth_query_execution_runtime::facade::request_execution::WorthQueryForeignAdvancementPhase;
use worth_query_execution_runtime::facade::provider_session::WorthQueryManagedGraphWorkSessionStartDenial;
use worth_relational::facade::indexes::DerivedIndexMaintenanceDenial;
use worth_relational::facade::authorization::{
    RelationalAuthorizationObservationDenial, RelationalAuthorizationPlanDenial,
};
use worth_runtime_bridge::facade::BridgeAuthorizationDenial;

#[derive(Eq, PartialEq)]
pub(super) enum NativeAuthorizationCause {
    Clock(WorthQueryRuntimeTimeDenial),
    Bridge(BridgeAuthorizationDenial),
    Observation(RelationalAuthorizationObservationDenial),
    Plan(RelationalAuthorizationPlanDenial),
    GraphSelection(WorthQueryGraphObligationSelectionDenial),
    GraphAdmission(WorthQueryGraphWorkAdmissionDenial),
    GraphSession(WorthQueryManagedGraphWorkSessionStartDenial),
    SelectorIndex(DerivedIndexMaintenanceDenial),
    OperationInstallation(WorthQueryApplicationOperationInstallationDenial),
    InputEncoding(ApplicationValueEncodeDenial),
    InputValidation(ApplicationValueValidationDenial),
    ProductSelection(crate::basis::WorthQueryProductBranchAdmissionDenial),
    ForeignPhase(WorthQueryForeignAdvancementPhase),
}

impl fmt::Debug for NativeAuthorizationCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Clock(cause) => f.debug_tuple("Clock").field(cause).finish(),
            Self::Bridge(cause) => f.debug_tuple("Bridge").field(&cause.kind()).finish(),
            Self::Observation(cause) => f
                .debug_tuple("Observation")
                .field(&format_args!("{cause}"))
                .finish(),
            Self::Plan(cause) => f.debug_tuple("Plan").field(cause).finish(),
            Self::GraphSelection(cause) => f.debug_tuple("GraphSelection").field(&cause.kind()).finish(),
            Self::GraphAdmission(_) => f.write_str("GraphAdmission"),
            Self::GraphSession(cause) => f.debug_tuple("GraphSession").field(cause).finish(),
            Self::SelectorIndex(_) => f.write_str("SelectorIndex"),
            Self::OperationInstallation(cause) => f.debug_tuple("OperationInstallation").field(&cause.kind()).finish(),
            Self::InputEncoding(_) => f.write_str("InputEncoding"),
            Self::InputValidation(_) => f.write_str("InputValidation"),
            Self::ProductSelection(_) => f.write_str("ProductSelection"),
            Self::ForeignPhase(_) => f.write_str("ForeignPhase"),
        }
    }
}

impl NativeAuthorizationCause {
    pub(super) fn error(&self) -> &(dyn Error + 'static) {
        match self {
            Self::Clock(cause) => cause,
            Self::Bridge(cause) => cause,
            Self::Observation(cause) => cause,
            Self::Plan(cause) => cause,
            Self::GraphSelection(cause) => cause,
            Self::GraphAdmission(cause) => cause,
            Self::GraphSession(cause) => cause,
            Self::SelectorIndex(cause) => cause,
            Self::OperationInstallation(cause) => cause,
            Self::InputEncoding(cause) => cause,
            Self::InputValidation(cause) => cause,
            Self::ProductSelection(cause) => cause,
            Self::ForeignPhase(cause) => cause,
        }
    }
}

impl ChargedBytes for NativeAuthorizationCause {
    fn additional_charged_bytes(&self) -> u64 {
        let detail = match self {
            Self::Bridge(cause) => cause.subject().len() as u64,
            Self::GraphSelection(cause) => cause.additional_charged_bytes(),
            Self::GraphAdmission(cause) => cause.additional_charged_bytes(),
            _ => 0,
        };
        (std::mem::size_of::<Self>() as u64)
            .saturating_add((2 * std::mem::size_of::<usize>()) as u64)
            .saturating_add(detail)
    }
}

impl Denial {
    pub fn trusted_time_unavailable(subject: &str, cause: WorthQueryRuntimeTimeDenial) -> Self {
        Self::retaining(
            AuthorizationRefusal::TrustedTimeUnavailable,
            subject,
            NativeAuthorizationCause::Clock(cause),
        )
    }

    pub fn bridge_evaluation_rejected(subject: &str, cause: BridgeAuthorizationDenial) -> Self {
        Self::retaining(
            AuthorizationRefusal::BridgeEvaluationRejected,
            subject,
            NativeAuthorizationCause::Bridge(cause),
        )
    }

    pub fn relational_observation_rejected(
        subject: &str,
        cause: RelationalAuthorizationObservationDenial,
    ) -> Self {
        if let RelationalAuthorizationObservationDenial::Execution(execution) = &cause {
            let mut denial = super::relational_read_denial(*execution, subject);
            denial.native_cause = Some(Arc::new(NativeAuthorizationCause::Observation(cause)));
            return denial;
        }
        Self::retaining(
            AuthorizationRefusal::RelationalObservationRejected,
            subject,
            NativeAuthorizationCause::Observation(cause),
        )
    }

    pub fn invalid_authorization_plan(
        subject: &str,
        cause: RelationalAuthorizationPlanDenial,
    ) -> Self {
        Self::retaining(
            AuthorizationRefusal::InvalidInstalledPolicy,
            subject,
            NativeAuthorizationCause::Plan(cause),
        )
    }

    pub fn selector_index_denied(subject: &str, cause: DerivedIndexMaintenanceDenial) -> Self {
        Self::retaining(
            AuthorizationRefusal::GraphWorkAdmissionUnavailable,
            subject,
            NativeAuthorizationCause::SelectorIndex(cause),
        )
    }

    pub fn graph_session_denied(subject: &str, cause: WorthQueryManagedGraphWorkSessionStartDenial) -> Self {
        Self::retaining(
            AuthorizationRefusal::GraphWorkAdmissionUnavailable,
            subject,
            NativeAuthorizationCause::GraphSession(cause),
        )
    }

    pub fn graph_admission_denied(subject: &str, cause: WorthQueryGraphWorkAdmissionDenial) -> Self {
        Self::retaining(
            AuthorizationRefusal::GraphWorkAdmissionUnavailable,
            subject,
            NativeAuthorizationCause::GraphAdmission(cause),
        )
    }

    pub fn graph_selection_denied(subject: &str, cause: WorthQueryGraphObligationSelectionDenial) -> Self {
        Self::retaining(
            AuthorizationRefusal::GraphWorkAdmissionUnavailable,
            subject,
            NativeAuthorizationCause::GraphSelection(cause),
        )
    }

    pub fn installed_operation_rejected(subject: &str, cause: WorthQueryApplicationOperationInstallationDenial) -> Self {
        Self::retaining(
            AuthorizationRefusal::StaleInstalledOperation,
            subject,
            NativeAuthorizationCause::OperationInstallation(cause),
        )
    }

    pub fn input_encoding_rejected(subject: &str, cause: ApplicationValueEncodeDenial) -> Self {
        Self::retaining(
            AuthorizationRefusal::InvalidOperationInput,
            subject,
            NativeAuthorizationCause::InputEncoding(cause),
        )
    }

    pub fn input_validation_rejected(subject: &str, cause: ApplicationValueValidationDenial) -> Self {
        Self::retaining(
            AuthorizationRefusal::InvalidOperationInput,
            subject,
            NativeAuthorizationCause::InputValidation(cause),
        )
    }

    pub fn product_selection_rejected(subject: &str, cause: crate::basis::WorthQueryProductBranchAdmissionDenial) -> Self {
        Self::retaining(
            AuthorizationRefusal::GraphWorkAdmissionUnavailable,
            subject,
            NativeAuthorizationCause::ProductSelection(cause),
        )
    }

    pub fn foreign_phase(subject: &str, cause: WorthQueryForeignAdvancementPhase) -> Self {
        Self::retaining(
            AuthorizationRefusal::ForeignPhase,
            subject,
            NativeAuthorizationCause::ForeignPhase(cause),
        )
    }

    fn retaining(
        refusal: AuthorizationRefusal,
        subject: &str,
        cause: NativeAuthorizationCause,
    ) -> Self {
        let mut denial = Self::new(
            super::WorthQueryOperationAuthorizationDenialKind::Refused(refusal),
            subject,
        );
        denial.native_cause = Some(Arc::new(cause));
        denial
    }
}
