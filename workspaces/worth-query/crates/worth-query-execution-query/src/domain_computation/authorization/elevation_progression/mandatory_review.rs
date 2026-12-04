use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use crate::domain_computation::authorization::operation_admission::capability_admission::preparation::observation::admitted_access::AdmittedCapabilityAccessRuntimeExt as _;
pub use worth_query_execution_attempt::facade::domain_computation::authorization::elevation_progression::mandatory_review::*;

use worth_query_declaration::facade::application_capability::ApplicationCapabilityRequest;
use worth_query_declaration::facade::application_schema::{
    ApplicationOperationMarkerIdentity, TypedMutationPreconditions,
};
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryInstalledApplicationOperation,
};

use super::super::capability_registry::WorthQueryElevationLifecycleOperationRole;
use super::super::operation_progression::{
    progress_capability_operation, WorthQueryCapabilityOperationProgression,
};
use super::super::{
    WorthQueryAdmittedApplicationCapabilityAccess, WorthQueryAdmittedApplicationOperation,
};
use super::context_identity::{selected_elevation_entity, selected_review_entity};
use super::operation_role::installed_lifecycle_owner;
use super::transition_contract::{review_decision_reads, review_program_targets};
use crate::domain_computation::primary_graph::{
    WorthQueryMandatoryReview, WorthQueryPrimaryGraphApplicationRuntime,
};
use worth_query_execution_contracts::facade::WorthQueryElevationClosureKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial;

super::terminal_admission::terminal_admission! {
    authorize_mandatory_review, authorize_mandatory_review_with_request,
    WorthQueryMandatoryReview, WorthQueryMandatoryReviewAuthorizationDenial, review_denial,
    bind_review, bind_mandatory_review, into_mandatory,
}

fn bind_review<Schema, Capability, Operation, Input>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    mandatory: &WorthQueryMandatoryReview,
    access: &WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
    operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
) -> Result<WorthQueryMandatoryReviewDraft, WorthQueryOperationAuthorizationDenial>
where
    Schema: ApplicationSchema,
    Operation: ApplicationOperationMarkerIdentity<Schema>,
    Input: ApplicationCapabilityRequest<Schema, Capability>,
    Input: 'static,
{
    let (capability_identity, installed) = installed_lifecycle_owner(
        runtime,
        access.installed_capability_identity(),
        operation,
        WorthQueryElevationLifecycleOperationRole::CompleteReview,
    )?;
    if !mandatory.belongs_to_lifecycle(
        runtime.runtime.authority_identity(),
        access.graph_work_branch(),
        capability_identity,
        installed.capability_authority_identity().as_ref(),
    ) {
        return Err(review_rejected(installed.contract().name()));
    }
    let elevation = selected_elevation_entity(access, installed)
        .ok_or_else(|| review_rejected(installed.contract().name()))?;
    if elevation != mandatory.elevation() {
        return Err(review_rejected(installed.contract().name()));
    }
    let review = mandatory.review();
    if selected_review_entity(access, installed) != Some(review) {
        return Err(review_rejected(installed.contract().name()));
    }
    let lifecycle = installed.elevation().as_ref().unwrap();
    let sample = runtime
        .runtime
        .authorization_clock
        .sample(lifecycle.temporal.timeline)
        .map_err(|cause| {
            WorthQueryOperationAuthorizationDenial::trusted_time_unavailable(
                installed.contract().name(),
                cause,
            )
        })?;
    let terminal_status = match mandatory.closure_kind() {
        WorthQueryElevationClosureKind::Revoked => lifecycle.lifecycle.revoked.clone(),
        WorthQueryElevationClosureKind::Expired => lifecycle.lifecycle.expired.clone(),
    };
    let definition = installed.contract().elevation().definition().unwrap();
    Ok(WorthQueryMandatoryReviewDraft {
        elevation,
        review,
        reviewer: access.principal_entity_id(),
        reviewed_at: sample.value().clone(),
        reviewed_at_field: lifecycle.lifecycle.reviewed_at.clone(),
        terminal_status,
        completed_status: lifecycle.lifecycle.review_completed.clone(),
        review_entity: definition.review().status().entity().to_string(),
        review_status_field: lifecycle.lifecycle.review_status.clone(),
        approver_relation: lifecycle.lifecycle.approver_relation,
        reviewer_relation: lifecycle.lifecycle.reviewer_relation,
        required_decision_reads: review_decision_reads(installed),
        required_program_targets: review_program_targets(installed),
        lifecycle_effect: super::lifecycle_effect::derive_lifecycle_effect(
            definition.lifecycle().complete_review(),
            access.capability_input(),
            installed.contract().name(),
        )?,
    })
}

fn review_denial(
    mandatory: WorthQueryMandatoryReview,
    denial: WorthQueryOperationAuthorizationDenial,
) -> WorthQueryMandatoryReviewAuthorizationDenial {
    WorthQueryMandatoryReviewAuthorizationDenial::new(denial, mandatory)
}

fn review_rejected(subject: impl Into<String>) -> WorthQueryOperationAuthorizationDenial {
    denial(
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::MandatoryReviewRejected,
        ),
        subject,
    )
}

fn denial(
    kind: WorthQueryOperationAuthorizationDenialKind,
    subject: impl Into<String>,
) -> WorthQueryOperationAuthorizationDenial {
    WorthQueryOperationAuthorizationDenial::new(kind, subject)
}
