//! Source and Parent admissions share one installed permission/session owner.
use super::*;
use super::super::managed_index::maintained_read::AudienceSource;
use crate::domain_computation::primary_graph::{
    WorthQueryIssuedSelectedPrincipal, WorthQueryIssuedSelectedScope,
};
use worth_query_declaration::facade::application_query::{
    ApplicationQueryParameterSet, ApplicationQueryScopeBinding,
};
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_contracts::facade::{
    WorthQueryOperationAuthorizationDenialKind as AuthorizationDenial,
    WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal,
};
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeBranchLifecycleInternalPort as _;
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial;
use worth_query_installation::facade::{
    WorthQueryInstalledApplicationQueryAuthorization, WorthQueryInstalledApplicationQueryBinding,
};

impl<Schema: ApplicationSchema> SourceQueryReaderAccess<'_, Schema> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn with_resolved_plan<
        B: ApplicationQueryBinding<Schema>,
        R,
        E: From<SourceQueryObservationStop>,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        installed: &WorthQueryInstalledApplicationQueryBinding<Schema, B>,
        parameters: ApplicationQueryParameterSet<B::Query>,
        principal: &WorthQueryIssuedSelectedPrincipal<
            '_,
            '_,
            Schema,
            B::Principal,
            B::PrincipalIdentity,
        >,
        scope: &WorthQueryIssuedSelectedScope<
            '_,
            '_,
            Schema,
            <B::ScopeBinding as ApplicationQueryScopeBinding<Schema>>::Scope,
        >,
        audience: Option<&AudienceSource<'_>>,
        native: &mut ApplicationQueryNativeAccess<'_>,
        consume: impl for<'plan> FnOnce(
            SourceReadPlan<'plan, Schema, B>,
            &mut ApplicationQueryNativeAccess<'_>,
        ) -> Result<R, E>,
    ) -> Result<R, E> {
        use SourceQueryObservationStop as Stop;
        let application = self.application;
        let selected = self.shared.selected();
        let access =
            WorthQueryApplicationQueryAccessContext::new(principal.principal(), scope.scope());
        let query = installed.query();
        let limits = application.resolve_application_query_limits(installed.limits());
        let query_maximum = NonZeroUsize::new(query.read_graph().maximum_result_count())
            .unwrap_or(NonZeroUsize::MAX);
        let (product, basis) = application
            .retain_selected_query_basis_admitted(self.shared)
            .map_err(|stop| self.record_control_refusal(Stop::Basis(stop)))?;
        if let Some(head_security) = self.head_security {
            let security = application
                .product_runtime
                .security_observation_for(execution, head_security.product())
                .map_err(|stop| {
                    self.record_control_refusal(Stop::Preparation {
                        phase: SourceQueryPreparationPhase::Permission,
                        cause: crate::domain_computation::primary_graph::product_operation::query::selection_denial(stop, query.name()),
                    })
                })?;
            let controls = WorthQueryApplicationQueryControls::retained_product_one_shot(
                security,
                self.shared.selected().product().retained_clone(),
                basis,
                limits.maximum_results().min(query_maximum),
                self.request,
            )
            .with_selection_origin(self.shared.selected().request_basis().origin())
            .with_original_settled_producer(
                self.shared.selected().original_settled_producer().cloned(),
            );
            let plan = if let Some(audience) = audience {
                let (parameters, controls) = application
                    .prepare_application_query_admission(query, &access, parameters, controls)
                    .map_err(Stop::Admission)?;
                application.finish_audience_source_admission(
                    execution, query, &access, parameters, controls, audience,
                )
            } else {
                application.admit_application_query(execution, query, &access, parameters, controls)
            }
                .map_err(|cause| {
                    self.record_control_refusal(Stop::Preparation {
                        phase: SourceQueryPreparationPhase::Permission,
                        cause,
                    })
                })?;
            self.confirm_retained_source_principal(
                execution,
                installed,
                principal.principal().principal_entity_id(),
                native,
            )
            .map_err(|stop| self.record_control_refusal(stop))?;
            return consume(plan, native);
        }
        if audience.is_some() {
            return Err(Stop::ForeignClosure.into());
        }
        let controls = WorthQueryApplicationQueryControls::selected_read_one_shot(
            product,
            basis,
            limits.maximum_results().min(query_maximum),
            self.request,
        )
        .map_err(|stop| {
            self.record_control_refusal(Stop::Read(WorthQueryAdmittedOneShotStop::Admission(stop)))
        })?
        .with_selection_origin(self.shared.selected().request_basis().origin())
        .with_original_settled_producer(
            self.shared.selected().original_settled_producer().cloned(),
        );
        let prepared =
            application.prepare_source_query_admission(query, &access, parameters, controls);
        let (parameters, controls) = prepared.map_err(|cause| {
            self.record_control_refusal(Stop::Preparation {
                phase: SourceQueryPreparationPhase::Parameters,
                cause,
            })
        })?;
        let permission = application
            .prepare_application_query_permission_with_parameters(
                execution,
                query,
                access,
                query.identity(),
                parameters,
                controls,
                selected,
                self.request,
                principal,
                scope,
                native,
            )
            .map_err(|cause| {
                self.record_control_refusal(Stop::Preparation {
                    phase: SourceQueryPreparationPhase::Permission,
                    cause,
                })
            })?;
        if let Some(control) = self.read_control() {
            permission
                .require_current_principal(control)
                .map_err(|cause| {
                    self.record_control_refusal(Stop::Preparation {
                        phase: SourceQueryPreparationPhase::Permission,
                        cause,
                    })
                })?;
        }
        let plan = application
            .finish_prepared_application_query_permission_with_native_access(
                execution, permission, native,
            )
            .map_err(|cause| {
                self.record_control_refusal(Stop::Preparation {
                    phase: SourceQueryPreparationPhase::Session,
                    cause,
                })
            })?;
        consume(plan, native)
    }

    fn confirm_retained_source_principal<B: ApplicationQueryBinding<Schema>>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        installed: &WorthQueryInstalledApplicationQueryBinding<Schema, B>,
        current_principal: worth_relational::facade::identity::EntityId,
        native: &mut ApplicationQueryNativeAccess<'_>,
    ) -> Result<(), SourceQueryObservationStop> {
        let requirement = match installed.query().authorization() {
            WorthQueryInstalledApplicationQueryAuthorization::Public => return Ok(()),
            WorthQueryInstalledApplicationQueryAuthorization::Ability(requirement) => requirement,
            WorthQueryInstalledApplicationQueryAuthorization::RowAbility(requirement) => {
                return Err(SourceQueryObservationStop::Preparation {
                    phase: SourceQueryPreparationPhase::Permission,
                    cause: WorthQueryApplicationQueryAdmissionDenial::from_authorization(
                        WorthQueryOperationAuthorizationDenial::new(
                            AuthorizationDenial::Refused(AuthorizationRefusal::PermissionDenied),
                            requirement.policy(),
                        ),
                    ),
                });
            }
        };
        let retained_principal = self
            .shared
            .selected()
            .resolve_candidate_principal_with_native_access(
                execution,
                installed.principal_binding(),
                self.principal.identity(),
                native,
            )
            .map_err(SourceQueryObservationStop::Principal)?;
        if retained_principal != Ok(current_principal) {
            return Err(SourceQueryObservationStop::Preparation {
                phase: SourceQueryPreparationPhase::Permission,
                cause: WorthQueryApplicationQueryAdmissionDenial::from_authorization(
                    WorthQueryOperationAuthorizationDenial::new(
                        AuthorizationDenial::Refused(AuthorizationRefusal::PermissionDenied),
                        requirement.policy(),
                    ),
                ),
            });
        }
        Ok(())
    }
}
