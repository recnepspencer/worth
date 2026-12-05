//! Admit the declared Parent scope and consume its authorization at the
//! managed-index lifecycle owner.
use crate::domain_computation::primary_graph::{
    application_query::managed_index::{
        WorthQueryManagedIndex, WorthQueryManagedIndexDenial as Denial,
    },
    WorthQueryApplicationQueryAccessContext, WorthQueryApplicationQueryAdmissionDenial,
    WorthQueryApplicationQueryAdmissionDenialKind as AdmissionKind,
    WorthQueryApplicationQueryControls, WorthQuerySelectedProductOperation,
};
use worth_query_admission::{
    facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal,
    integration::admit_managed_index_readiness_parameters,
};
use worth_query_declaration::facade::{
    application_query::{
        ApplicationManagedIndexBinding, ApplicationQueryBinding, ApplicationQueryScopeBinding,
    },
    application_schema::ApplicationSchema,
};
use worth_query_execution_contracts::facade::{
    WorthQueryOperationAuthorizationDenialKind, WorthQueryOperationAuthorizationRefusalKind,
};
use worth_query_execution_lineage::facade::primary_graph::request_context::WorthQueryProductQueryControls;
use worth_query_execution_runtime::facade::request_execution::{
    phase_custody::execution_request_for, WorthQueryAdvancementPhase,
};
use worth_query_installation::facade::WorthQueryInstalledApplicationQueryBinding;

type Access<'a, S, B> = WorthQueryApplicationQueryAccessContext<
    'a,
    S,
    <B as ApplicationQueryBinding<S>>::Principal,
    <B as ApplicationQueryBinding<S>>::PrincipalIdentity,
    <<B as ApplicationQueryBinding<S>>::ScopeBinding as ApplicationQueryScopeBinding<S>>::Scope,
>;

impl<'a, S: ApplicationSchema> WorthQuerySelectedProductOperation<'a, S> {
    pub fn ensure_managed_index_without_probe<
        B: ApplicationQueryBinding<S>,
        I: ApplicationManagedIndexBinding<S>,
    >(
        self,
        phase: &WorthQueryAdvancementPhase<'_>,
        binding: &'a WorthQueryInstalledApplicationQueryBinding<S, B>,
        external: &WorthQueryAuthenticatedExternalPrincipal<S>,
        access: &Access<'a, S, B>,
        controls: WorthQueryProductQueryControls<'a>,
    ) -> Result<
        Result<WorthQueryManagedIndex<S, I>, Denial>,
        WorthQueryApplicationQueryAdmissionDenial,
    > {
        let query = binding.query();
        let execution =
            execution_request_for(phase, &self.application().product_runtime).map_err(|_| {
                WorthQueryApplicationQueryAdmissionDenial::new(
                    AdmissionKind::Authorization(
                        WorthQueryOperationAuthorizationDenialKind::Refused(
                            WorthQueryOperationAuthorizationRefusalKind::ForeignPhase,
                        ),
                    ),
                    query.name(),
                )
            })?;
        let origin = self.request_basis().origin();
        let producer = self.original_settled_producer().cloned();
        let (application, product, basis) = self.into_parts();
        let controls = WorthQueryApplicationQueryControls::product_one_shot(
            product,
            basis,
            controls.maximum_results(),
            controls.request(),
        )
        .with_selection_origin(origin)
        .with_original_settled_producer(producer);
        application.validate_application_query_admission(query, access, &controls)?;
        let parameters = admit_managed_index_readiness_parameters(query).map_err(|denial| {
            WorthQueryApplicationQueryAdmissionDenial::new(
                AdmissionKind::Parameter(denial.kind()),
                denial.parameter(),
            )
        })?;
        let plan = application.finish_application_query_admission(
            &execution, query, access, parameters, controls, None,
        )?;
        Ok(application.ensure_application_managed_index_ready(phase, binding, external, plan))
    }
}
