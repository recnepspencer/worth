//! The session door onto an installed reading: admit the caller on the branch
//! head, then let the reading's owner answer.
use super::WorthQuerySelectedProductOperation;
mod applied;
use crate::basis::{
    WorthQueryProductBranch, WorthQueryProductBranchAdmissionDenial,
    WorthQueryProductBranchAdmissionRefusalKind,
};
use crate::domain_computation::primary_graph::ordinary_read::reading_execution::AdmittedReading;
use crate::domain_computation::primary_graph::ordinary_read::{
    WorthQueryInstalledReadingAnswer, WorthQueryReadingDenial, WorthQueryReadingMeta,
    WorthQuerySessionReading, WorthQuerySignalReadingRequest,
};
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationReadObservation, WorthQueryEntityResolutionDenial,
    WorthQueryEntityResolutionDenialKind, WorthQueryEntityResolutionRefusalKind,
    WorthQueryPrimaryGraphApplicationRuntime, WorthQueryPrincipalResolutionMode,
};
use serde::Serialize;
use std::sync::Arc;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_declaration::facade::application_schema::{
    ApplicationBindingContext, ApplicationOperationMarkerIdentity, ApplicationOperationRef,
    ApplicationSchema, ApplicationStructuredValueBinding, TypedMutationPreconditions,
};
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionDenial;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial;
use worth_query_installation::facade::{
    WorthQueryApplicationOperationInstallationDenial, WorthQueryPrincipalBindingInstallationDenial,
};

type ReadInput<Schema, R> =
    <<<R as WorthQueryReadingMeta<Schema>>::Operation as ApplicationOperationMarkerIdentity<
        Schema,
    >>::InputBinding as ApplicationStructuredValueBinding>::Value;
type RootValue<Schema, R> =
    <<R as WorthQuerySessionReading<Schema>>::Root as RecordSelection>::Value;
type ReadingAdmission<Schema, R> =
    crate::domain_computation::primary_graph::WorthQueryAdmittedApplicationOperation<
        Schema,
        <R as WorthQueryReadingMeta<Schema>>::Operation,
        ReadInput<Schema, R>,
        <R as WorthQueryReadingMeta<Schema>>::Scope,
    >;

/// Why a session's reading returned no answer. Nothing was kept or written.
#[derive(Debug)]
pub enum WorthQuerySessionReadingDenial<Stopped> {
    /// The principal binding is not installed in this runtime.
    PrincipalBinding(WorthQueryPrincipalBindingInstallationDenial),
    /// The reading's operation is not installed in this runtime.
    Operation(WorthQueryApplicationOperationInstallationDenial),
    /// The branch head could not be selected.
    Branch(WorthQueryProductBranchAdmissionDenial),
    /// The caller is not admitted.
    Principal(WorthQueryPrincipalResolutionDenial),
    /// The root did not resolve at the branch head.
    Root(WorthQueryEntityResolutionDenial),
    /// The caller may not read there.
    Authorization(WorthQueryOperationAuthorizationDenial),
    /// The reading itself returned no answer.
    Reading(WorthQueryReadingDenial<Stopped>),
}

worth_query_admission::query_denial_report!(
    impl [Stopped: std::fmt::Debug + Send + Sync + 'static] WorthQuerySessionReadingDenial<Stopped>,
    "query.execution.session_reading",
    "The session's reading returned no answer.",
    match {
        Self::PrincipalBinding(cause) => (NotFound; cause),
        Self::Operation(cause) => (NotFound; cause),
        Self::Branch(cause) => (from cause),
        Self::Principal(cause) => (from cause),
        Self::Root(cause) => (from cause),
        Self::Authorization(cause) => (from cause),
        Self::Reading(cause) => (from cause),
    }
);

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Answers reading `R` for `caller` at the retained basis or branch head.
    ///
    /// The caller is admitted before anything kept is consulted, and no
    /// admission outlives the observation.
    pub fn read_installed_reading<R>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        branch: WorthQueryProductBranch,
        observation: Option<&WorthQueryApplicationReadObservation>,
        caller: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        root: &RootValue<Schema, R>,
        parameters: &R::Parameters,
        overlay: Option<WorthQuerySignalReadingRequest<'_>>,
    ) -> Result<
        WorthQueryInstalledReadingAnswer<R::Value>,
        WorthQuerySessionReadingDenial<R::Stopped>,
    >
    where
        R: WorthQuerySessionReading<Schema>,
        R::Parameters: Serialize,
        R::Value: Send + Sync + 'static,
        ReadInput<Schema, R>: 'static,
        RootValue<Schema, R>: Clone,
    {
        let (admission, retained) =
            self.admit_installed_reading::<R>(phase, branch, observation, caller, request, root)?;
        let admitted = AdmittedReading {
            phase,
            runtime: self.product_runtime(),
            admission,
            retained: retained.as_ref(),
            applied: None,
            parameters,
        };
        match overlay {
            Some(overlay) => self
                .mutation_projection
                .read_admitted_signal::<R, _>(admitted, overlay)
                .map(WorthQueryInstalledReadingAnswer::Signal),
            None => self
                .mutation_projection
                .read_admitted_reading::<R, _>(admitted)
                .map(WorthQueryInstalledReadingAnswer::Plain),
        }
        .map_err(WorthQuerySessionReadingDenial::Reading)
    }

    fn admit_installed_reading<R>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        branch: WorthQueryProductBranch,
        observation: Option<&WorthQueryApplicationReadObservation>,
        caller: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        root: &RootValue<Schema, R>,
    ) -> Result<
        (
            ReadingAdmission<Schema, R>,
            Option<crate::basis::WorthQueryProductBranchLease>,
        ),
        WorthQuerySessionReadingDenial<R::Stopped>,
    >
    where
        R: WorthQuerySessionReading<Schema>,
        ReadInput<Schema, R>: 'static,
        RootValue<Schema, R>: Clone,
    {
        use WorthQuerySessionReadingDenial as Denial;
        let schema = self.installed_schema();
        let binding = schema
            .principal_binding(R::Context::principal_binding())
            .map_err(Denial::PrincipalBinding)?;
        let operation = schema
            .installed_operation::<R::Operation, ReadInput<Schema, R>>(
                ApplicationOperationRef::from_declaration(),
            )
            .map_err(Denial::Operation)?;
        {
            let selected = self
                .select_reading_head(phase, branch, observation)
                .map_err(Denial::Branch)?;
            let principal = selected
                .resolve_authenticated_principal(
                    phase,
                    &binding,
                    caller,
                    request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .map_err(Denial::Principal)?;
            let scope = selected
                .resolve_entity(
                    phase,
                    R::root(),
                    root.clone(),
                    request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .map_err(Denial::Root)?;
            let admission = selected
                .authorize_operation(
                    phase,
                    &principal,
                    &scope,
                    &operation,
                    TypedMutationPreconditions::default(),
                    request,
                )
                .map_err(Denial::Authorization)?;
            let retained = observation
                .map(|observation| {
                    self.select_reading_observation::<R>(
                        phase,
                        &selected,
                        observation,
                        (root, scope.entity_id()),
                        request,
                    )
                })
                .transpose()?;
            if let (Some(retained), Some(_)) =
                (&retained, operation.contracts().reading_scope_path())
            {
                let inconsistent = || {
                    Denial::Authorization(WorthQueryOperationAuthorizationDenial::inconsistent(
                        operation.operation(),
                    ))
                };
                let related = match admission.authorization() {
                    Some(crate::domain_computation::authorization::WorthQueryRetainedAuthorizationDecisionFacts::Abilities { decisions, .. }) =>
                        decisions.first().and_then(|decision| decision.resolved_reading_scope()),
                    _ => None,
                }.ok_or_else(inconsistent)?;
                let execution = worth_query_execution_runtime::facade::request_execution::phase_custody::request_for_source(
                    phase, selected.product().relational_basis().observation().identity().runtime_instance_id(),
                ).map_err(|_| inconsistent())?;
                self.mutation_projection
                    .require_same_reading_scope(&execution, retained, related, scope.entity_name())
                    .map_err(|cause| Denial::Authorization(
                        crate::domain_computation::authorization::admission::operation_observation::reading_scope_refusal(
                            cause, operation.operation(),
                        )
                    ))?;
            }
            Ok((admission, retained))
        }
    }

    /// A current grant may disclose only the same entity in the retained basis.
    fn select_reading_observation<R>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        current: &WorthQuerySelectedProductOperation<'_, Schema>,
        observation: &WorthQueryApplicationReadObservation,
        (root, authorized): (
            &RootValue<Schema, R>,
            worth_relational::facade::identity::EntityId,
        ),
        request: &WorthQueryRequestScope,
    ) -> Result<
        crate::basis::WorthQueryProductBranchLease,
        WorthQuerySessionReadingDenial<R::Stopped>,
    >
    where
        R: WorthQuerySessionReading<Schema>,
        RootValue<Schema, R>: Clone,
    {
        use WorthQuerySessionReadingDenial as Denial;
        if observation.branch_incarnation() != current.product().lifecycle_incarnation() {
            return Err(Denial::Branch(
                WorthQueryProductBranchAdmissionDenial::Refused(
                    WorthQueryProductBranchAdmissionRefusalKind::IncarnationChanged,
                ),
            ));
        }
        // Authorization and root resolution already ran against this exact
        // occurrence. Share its admitted custody instead of opening another
        // Bridge lease and Native snapshot for each reader of an unchanged pin.
        if self.matches_retained_read(current, observation) {
            return Ok(current.product().retained_clone());
        }
        let retained = self
            .select_application_read_observation(phase, observation)
            .map_err(Denial::Branch)?;
        let pinned_root = retained
            .resolve_entity(
                phase,
                R::root(),
                root.clone(),
                request,
                WorthQueryPrincipalResolutionMode::Ordinary,
            )
            .map_err(Denial::Root)?;
        if pinned_root.entity_id() != authorized {
            return Err(Denial::Root(WorthQueryEntityResolutionDenial::new(
                WorthQueryEntityResolutionDenialKind::Refused(
                    WorthQueryEntityResolutionRefusalKind::UnknownEntity,
                ),
                R::root().field(),
            )));
        }
        Ok(retained.into_parts().1)
    }
}
