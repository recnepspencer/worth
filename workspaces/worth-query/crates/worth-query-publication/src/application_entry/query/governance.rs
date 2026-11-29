//! Selects the existing capability owner before a query can acquire READ.
use super::*;
use worth_query_declaration::facade::{
    application_capability::{ApplicationCapabilityRef, ApplicationCapabilityRequest},
    application_schema::{ApplicationOperationMarkerIdentity, ApplicationOperationRef},
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryAdmittedApplicationCapabilityAccess, WorthQueryApprovedElevation,
    WorthQueryAuthenticatedPrincipal, WorthQueryOperationAuthorizationDenial,
    WorthQuerySelectedProductOperation,
};
use worth_query_installation::facade::{
    WorthQueryApplicationCapabilityInstallationDenial, WorthQueryInstalledApplicationCapability,
};

pub(super) enum QueryGovernance<'a, S, C, O, I> {
    Ordinary,
    Capability {
        capability: ApplicationCapabilityRef<S, C>,
        operation: ApplicationOperationRef<S, O, I>,
        input: I,
    },
    ApprovedElevation {
        approved: &'a WorthQueryApprovedElevation,
        capability: ApplicationCapabilityRef<S, C>,
        operation: ApplicationOperationRef<S, O, I>,
        input: I,
    },
}

pub(super) struct InstalledQueryGovernance<'a, S, C, O, I> {
    approved: Option<&'a WorthQueryApprovedElevation>,
    capability: WorthQueryInstalledApplicationCapability<S, C, O, I>,
    input: I,
}

impl<'a, S: ApplicationSchema, C, O, I> QueryGovernance<'a, S, C, O, I> {
    pub(super) fn install(
        self,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    ) -> Result<
        Option<InstalledQueryGovernance<'a, S, C, O, I>>,
        WorthQueryApplicationCapabilityInstallationDenial,
    > {
        let (approved, capability, operation, input) = match self {
            Self::Ordinary => return Ok(None),
            Self::Capability {
                capability,
                operation,
                input,
            } => (None, capability, operation, input),
            Self::ApprovedElevation {
                approved,
                capability,
                operation,
                input,
            } => (Some(approved), capability, operation, input),
        };
        let capability = application
            .installed_schema()
            .capability(capability, operation)?;
        Ok(Some(InstalledQueryGovernance {
            approved,
            capability,
            input,
        }))
    }
}

impl<S, C, O, I> InstalledQueryGovernance<'_, S, C, O, I>
where
    S: ApplicationSchema,
    O: ApplicationOperationMarkerIdentity<S> + 'static,
    O::InputBinding: ApplicationStructuredValueBinding<Value = I>,
    I: ApplicationCapabilityRequest<S, C> + 'static,
{
    pub(super) fn admit<P, PI>(
        self,
        selected: &WorthQuerySelectedProductOperation<'_, S>,
        phase: &AdvancementPhase<'_>,
        principal: &WorthQueryAuthenticatedPrincipal<S, P, PI>,
        request: &WorthQueryRequestScope,
    ) -> Result<
        WorthQueryAdmittedApplicationCapabilityAccess<S, C, O, I>,
        WorthQueryOperationAuthorizationDenial,
    > {
        match self.approved {
            Some(approved) => selected.admit_approved_elevation_access(
                phase,
                approved,
                principal,
                &self.capability,
                self.input,
                request,
            ),
            None => selected.admit_capability_access(
                phase,
                principal,
                &self.capability,
                self.input,
                request,
            ),
        }
    }
}
