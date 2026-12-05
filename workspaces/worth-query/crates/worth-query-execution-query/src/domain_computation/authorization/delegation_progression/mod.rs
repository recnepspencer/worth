use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
use crate::domain_computation::authorization::operation_admission::capability_admission::preparation::observation::admitted_access::AdmittedCapabilityAccessRuntimeExt as _;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_declaration::facade::{
    application_capability::{
        ApplicationCapabilityDelegationRequest, ApplicationCapabilityRequest,
    },
    application_schema::TypedMutationPreconditions,
};
use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryInstalledApplicationCapability,
    WorthQueryInstalledApplicationOperation,
};

use super::operation_progression::{
    progress_capability_operation, WorthQueryCapabilityOperationProgression,
};
use super::{
    WorthQueryAdmittedApplicationCapabilityAccess, WorthQueryAdmittedApplicationOperation,
};

use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;

mod binding;
mod replay;
pub use binding::WorthQueryDelegationActivationEffect;
pub mod support;
use support::authorize_target_support;

fn validate_activation_operation<Schema, Operation, Input>(
    installed: &super::capability_registry::WorthQueryInstalledCapabilityPlan,
    operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
) -> Result<(), WorthQueryOperationAuthorizationDenial> {
    let activation = installed
        .delegation()
        .activation
        .as_ref()
        .ok_or_else(|| delegation_denial(installed))?;
    if activation.operation == operation.operation()
        && activation.operation_type == operation.operation()
        && activation.input_type == operation.input_type()
    {
        Ok(())
    } else {
        Err(delegation_denial(installed))
    }
}

fn stale(subject: impl Into<String>) -> WorthQueryOperationAuthorizationDenial {
    denial(
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::StaleInstalledOperation,
        ),
        subject,
    )
}

fn delegation_denial(
    installed: &super::capability_registry::WorthQueryInstalledCapabilityPlan,
) -> WorthQueryOperationAuthorizationDenial {
    denial(
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::DelegationRejected,
        ),
        installed.contract().name(),
    )
}

fn denial(
    kind: WorthQueryOperationAuthorizationDenialKind,
    subject: impl Into<String>,
) -> WorthQueryOperationAuthorizationDenial {
    WorthQueryOperationAuthorizationDenial::new(kind, subject)
}

mod coordination;
