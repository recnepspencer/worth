//! The session door onto an installed reading: admit the caller on the branch
//! head, then let the reading's owner answer.
use crate::basis::{WorthQueryProductBranch, WorthQueryProductBranchAdmissionDenial};
use crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenial;
use crate::domain_computation::primary_graph::ordinary_read::reading_execution::AdmittedReading;
use crate::domain_computation::primary_graph::ordinary_read::{
    WorthQueryReadingDenial, WorthQueryReadingMeta, WorthQuerySessionReading,
};
use crate::domain_computation::primary_graph::{
    WorthQueryAdvancementPhase, WorthQueryEntityResolutionDenial,
    WorthQueryPrimaryGraphApplicationRuntime, WorthQueryPrincipalResolutionDenial,
    WorthQueryPrincipalResolutionMode,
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
use worth_query_installation::facade::{
    WorthQueryApplicationOperationInstallationDenial, WorthQueryPrincipalBindingInstallationDenial,
};

type ReadInput<Schema, R> =
    <<<R as WorthQueryReadingMeta<Schema>>::Operation as ApplicationOperationMarkerIdentity<
        Schema,
    >>::InputBinding as ApplicationStructuredValueBinding>::Value;
type RootValue<Schema, R> =
    <<R as WorthQuerySessionReading<Schema>>::Root as RecordSelection>::Value;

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
    /// Answers reading `R` for `caller` at `branch`'s head.
    ///
    /// The caller is admitted before anything kept is consulted, and no
    /// admission outlives the observation.
    pub fn read_installed_reading<R>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        branch: WorthQueryProductBranch,
        caller: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        root: RootValue<Schema, R>,
        parameters: &R::Parameters,
    ) -> Result<Arc<R::Value>, WorthQuerySessionReadingDenial<R::Stopped>>
    where
        R: WorthQuerySessionReading<Schema>,
        R::Parameters: Serialize,
        R::Value: Send + Sync + 'static,
        ReadInput<Schema, R>: 'static,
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
        let admission = {
            let selected = self
                .on_branch(branch)
                .select(phase)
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
                    root,
                    request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .map_err(Denial::Root)?;
            selected
                .authorize_operation(
                    phase,
                    &principal,
                    &scope,
                    &operation,
                    TypedMutationPreconditions::default(),
                    request,
                )
                .map_err(Denial::Authorization)?
        };
        self.mutation_projection
            .read_admitted_reading::<R, _>(AdmittedReading {
                phase,
                runtime: self.product_runtime(),
                admission,
                parameters,
            })
            .map_err(Denial::Reading)
    }
}
