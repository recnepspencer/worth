//! Atomic elevation upper-bound and current-support observation.

use crate::domain_computation::authorization::delegation_admission::WorthQueryCapabilityObservationPosture;
use crate::domain_computation::authorization::fork_ceiling::GovernedCapabilityObservation;
use std::sync::Arc;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;

use worth_query_declaration::facade::application_capability::ApplicationCapabilityElevationRequestProjection;
use worth_query_installation::facade::ApplicationSchema;

use super::WorthQueryExactCapabilityObservation;
use crate::domain_computation::authorization::capability_registry::WorthQueryInstalledCapabilityPlan;
use crate::domain_computation::authorization::elevation_progression::{
    WorthQueryCurrentElevationSupport, WorthQueryElevationUpperBound,
    WorthQueryObservedElevationSupport,
};
use crate::domain_computation::authorization::retained_capability_request::WorthQueryRetainedCapabilityRequest;
use crate::domain_computation::authorization::{
    WorthQueryRetainedCapabilitySupport, WorthQueryRuntimeTimeSample,
};
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial;

impl<Schema> WorthQueryExactCapabilityObservation<'_, Schema>
where
    Schema: ApplicationSchema,
{
    pub fn resolve_elevation_identity(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        capability_identity: [u8; 32],
        installed: &WorthQueryInstalledCapabilityPlan,
        value: worth_foundational::facade::AspectValue,
    ) -> Result<worth_relational::facade::identity::EntityId, WorthQueryOperationAuthorizationDenial>
    {
        self.validate_plan(capability_identity, installed)?;
        let field = installed
            .contract()
            .elevation()
            .definition()
            .ok_or_else(|| rejected(installed))?
            .identity();
        self.resolve_lifecycle_field(execution, field, value)
            .map(|resolved| resolved.entity_id())
    }

    pub fn resolve_review_identity(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        capability_identity: [u8; 32],
        installed: &WorthQueryInstalledCapabilityPlan,
        value: worth_foundational::facade::AspectValue,
    ) -> Result<worth_relational::facade::identity::EntityId, WorthQueryOperationAuthorizationDenial>
    {
        self.validate_plan(capability_identity, installed)?;
        let field = installed
            .contract()
            .elevation()
            .definition()
            .ok_or_else(|| rejected(installed))?
            .review()
            .identity();
        self.resolve_lifecycle_field(execution, field, value)
            .map(|resolved| resolved.entity_id())
    }

    pub fn resolve_elevation_upper_bound<Scope, Context>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        capability_identity: [u8; 32],
        installed: &WorthQueryInstalledCapabilityPlan,
        proposed: &ApplicationCapabilityElevationRequestProjection<Schema, Scope, Context>,
        sample: &WorthQueryRuntimeTimeSample,
    ) -> Result<WorthQueryObservedElevationSupport, WorthQueryOperationAuthorizationDenial> {
        self.validate_plan(capability_identity, installed)?;
        let target = self.resolve_request(execution, proposed.target())?;
        let grant = self.resolve_selector(execution, proposed.grant())?;
        if grant.entity_kind() != installed.grant_kind() {
            return Err(rejected(installed));
        }
        let retained = WorthQueryRetainedCapabilityRequest::capture(
            capability_identity,
            self.principal,
            proposed.target(),
            &target,
        );
        let observation = self.bind_capability_observation(installed, &retained, sample)?;
        let observed = observation.observe_governed_capability(
            execution,
            self.runtime,
            WorthQueryCapabilityObservationPosture::UpperBound,
            Some(grant.entity_id()),
            None,
        )?;
        let (decision, expiry) = observed
            .into_refresh_for_grant(grant.entity_id())
            .map_err(|()| rejected(installed))?;
        Ok(WorthQueryObservedElevationSupport::new(
            WorthQueryElevationUpperBound::capture(
                capability_identity,
                self.principal,
                proposed.target(),
                &target,
                grant.entity_id(),
            ),
            WorthQueryRetainedCapabilitySupport::elevation_upper_bound(
                decision,
                Arc::clone(installed.capability_authority_identity()),
                grant.entity_id(),
                retained,
                sample.clone(),
                expiry,
            ),
        ))
    }

    pub fn observe_current_elevation_support(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        installed: &WorthQueryInstalledCapabilityPlan,
        supporting: &WorthQueryRetainedCapabilitySupport,
    ) -> Result<WorthQueryCurrentElevationSupport, WorthQueryOperationAuthorizationDenial> {
        self.validate_plan(supporting.request().capability_identity(), installed)?;
        let sample = self.runtime.sample_capability_time(installed)?;
        let expected = supporting.decision();
        if !expected
            .remains_current_in(
                execution,
                self.relational,
                self.snapshot,
                self.runtime.runtime.authorization.bridge(),
            )
            .map_err(|cause| {
                worth_query_execution_runtime::facade::relational_read_denial(
                    cause,
                    "authorization currentness",
                )
            })?
        {
            return Err(stale(installed.contract().name()));
        }
        let observation =
            self.bind_capability_observation(installed, supporting.request(), &sample)?;
        let observed = observation.observe_governed_capability(
            execution,
            self.runtime,
            WorthQueryCapabilityObservationPosture::UpperBound,
            Some(supporting.grant()),
            Some(expected),
        )?;
        Ok(WorthQueryCurrentElevationSupport::new(sample, observed))
    }

    fn validate_plan(
        &self,
        capability_identity: [u8; 32],
        installed: &WorthQueryInstalledCapabilityPlan,
    ) -> Result<(), WorthQueryOperationAuthorizationDenial> {
        let owned = self
            .runtime
            .runtime
            .authorization
            .capability_plan_by_identity(&capability_identity)
            .ok_or_else(|| stale(installed.contract().name()))?;
        std::ptr::eq(owned, installed)
            .then_some(())
            .ok_or_else(|| stale(installed.contract().name()))
    }
}

fn rejected(
    installed: &WorthQueryInstalledCapabilityPlan,
) -> WorthQueryOperationAuthorizationDenial {
    WorthQueryOperationAuthorizationDenial::new(
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::ElevationProjectionRejected,
        ),
        installed.contract().name(),
    )
}

fn stale(subject: impl Into<String>) -> WorthQueryOperationAuthorizationDenial {
    WorthQueryOperationAuthorizationDenial::new(
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::StaleAuthorization,
        ),
        subject,
    )
}
