//! Original principal admission on a supplied native Query borrow.
use super::*;
use crate::domain_computation::primary_graph::application_query::ApplicationQueryNativeAccess;
use crate::domain_computation::primary_graph::resolution::fork_ceiling::IdentityBasis;
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity;
use worth_query_execution_attempt::facade::domain_computation::primary_graph::authenticated_principal::GlobalPrincipalCurrentness;
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

impl<'runtime, Schema: ApplicationSchema>
    crate::domain_computation::primary_graph::WorthQuerySelectedProductOperation<'runtime, Schema>
{
    pub fn resolve_authenticated_principal_admitted_with_native_access<
        Binding,
        Mapping,
        Principal,
        PrincipalIdentity,
        PrincipalIdentityBinding,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        installed_binding: &WorthQueryInstalledPrincipalBinding<
            Schema,
            Binding,
            Mapping,
            Principal,
            PrincipalIdentity,
            PrincipalIdentityBinding,
        >,
        external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        scope: &WorthQueryRequestScope,
        mode: WorthQueryPrincipalResolutionMode,
        validated: Option<&worth_query_installation::facade::WorthQueryValidatedPrincipalBinding>,

        native: &mut ApplicationQueryNativeAccess<'_>,
    ) -> Result<
        WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
        WorthQueryPrincipalResolutionDenial,
    >
    where
        PrincipalIdentityBinding: ApplicationIdentityScalarValueBinding<Value = PrincipalIdentity>,
        PrincipalIdentity: 'static,
    {
        let binding = installed_binding.binding();
        validate_principal_clock(
            self.application().authorization_clock.admission_clock(),
            external.clock(),
            scope,
            binding,
        )?;
        admit_resolution_request(scope, binding, external.is_expired())?;
        self.require_principal_environment(external, binding)?;
        let runtime = self.application().execution();
        if let Some(validated) = validated {
            if !runtime
                .installed_packages()
                .retains_validated_principal_binding(validated, installed_binding)
            {
                return Err(resolution_denial(
                    WorthQueryPrincipalResolutionDenialKind::Refused(
                        PrincipalRefusal::ForeignRuntime,
                    ),
                    binding,
                ));
            }
        } else {
            runtime
                .installed_packages()
                .validate_principal_binding(installed_binding)
                .map_err(|denial| principal_binding_resolution_denial(denial.kind(), binding))?;
        }
        if installed_binding.global_source().is_some() {
            if external.binding_identity() != installed_binding.binding_identity() {
                return Err(resolution_denial(
                    WorthQueryPrincipalResolutionDenialKind::Refused(
                        PrincipalRefusal::ForeignRuntime,
                    ),
                    binding,
                ));
            }
            let evidence = self.resolve_global_subject(
                execution,
                native,
                installed_binding,
                external.identity(),
                mode,
            )?;
            validate_principal_clock(
                self.application().authorization_clock.admission_clock(),
                external.clock(),
                scope,
                binding,
            )?;
            admit_resolution_request(scope, binding, external.is_expired())?;
            return Ok(WorthQueryAuthenticatedPrincipal::mint(external, evidence));
        }
        let (graph, layout) = principal_graph_binding(runtime, binding)?;
        if graph.binding_identity() != installed_binding.binding_identity()
            || external.binding_identity() != installed_binding.binding_identity()
        {
            return Err(resolution_denial(
                WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::ForeignRuntime),
                binding,
            ));
        }
        let expected_identity = WorthQueryExternalPrincipalIdentityBinding::encode(
            external.identity(),
        )
        .map_err(|_| {
            resolution_denial(
                WorthQueryPrincipalResolutionDenialKind::Refused(
                    PrincipalRefusal::StalePrincipalProof,
                ),
                binding,
            )
        })?;
        let evidence = native.with_runtime(graph, execution, || resolution_denial(
            WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::ForeignRuntime), binding,
        ), |relational| {
            let view = relational
                .read_truth()
                .project_snapshot_in_request(self.request_basis().application_basis().snapshot_handle(), execution)
                .map_err(|cause| entity_lookup_resolution_denial(worth_relational::facade::indexes::BoundedEntityFieldLookupDenialKind::Execution(cause), binding))?
                .ok_or_else(|| {
                    resolution_denial(
                        WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::StalePrincipalProof),
                        binding,
                    )
                })?;
            let resolution = WorthQueryPrincipalSnapshotResolution {
                binding,
                layout,
                expected_identity: &expected_identity,
                mode,
                runtime_authority: runtime.authority_identity(),
                binding_identity: graph.binding_identity().clone(),
            };
            let first = crate::domain_computation::primary_graph::resolution::admitted::resolve_at_snapshot(execution, relational, &view, &resolution, installed_binding);
            let result = match first {
                Err(crate::domain_computation::primary_graph::resolution::admitted::AdmittedPrincipalResolutionStop::Index(
                    BoundedEntityFieldLookupDenialKind::ExactGenerationUnavailable,
                )) => {
                    ensure_selected_field_indexes_admitted(execution, relational, self.product().relational_basis(), &[layout.index_id])
                    .map_err(|stop| match stop {
                        SelectedFieldIndexAdmissionStop::Admission(stop) => {
                            principal_admission_denial(stop, binding)
                        }
                        SelectedFieldIndexAdmissionStop::Native => resolution_denial(
                            WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::IdentityIndexUnavailable),
                            binding,
                        ),
                    })?;
                    crate::domain_computation::primary_graph::resolution::admitted::resolve_at_snapshot(execution, relational, &view, &resolution, installed_binding)
                }
                other => other,
            };
            let evidence = result.map_err(|stop| match stop {

                crate::domain_computation::primary_graph::resolution::admitted::AdmittedPrincipalResolutionStop::Index(kind) => {
                    entity_lookup_resolution_denial(kind, binding)
                }
                crate::domain_computation::primary_graph::resolution::admitted::AdmittedPrincipalResolutionStop::Semantic(kind) => {
                    resolution_denial(kind, binding)
                }
            })?;
            self.require_principal_ceiling(execution, relational, external, (binding, layout), evidence.principal_entity_id)?;
            Ok(evidence)
        })?;
        validate_principal_clock(
            self.application().authorization_clock.admission_clock(),
            external.clock(),
            scope,
            binding,
        )?;
        admit_resolution_request(scope, binding, external.is_expired())?;
        Ok(WorthQueryAuthenticatedPrincipal::mint(external, evidence))
    }

    pub(super) fn resolve_global_subject<
        Binding,
        Mapping,
        Principal,
        PrincipalIdentity,
        PrincipalIdentityBinding,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        native: &mut ApplicationQueryNativeAccess<'_>,
        installed: &WorthQueryInstalledPrincipalBinding<
            Schema,
            Binding,
            Mapping,
            Principal,
            PrincipalIdentity,
            PrincipalIdentityBinding,
        >,
        external: &WorthQueryExternalPrincipalIdentity,
        mode: WorthQueryPrincipalResolutionMode,
    ) -> Result<
        WorthQueryResolvedPrincipalEvidence<PrincipalIdentity>,
        WorthQueryPrincipalResolutionDenial,
    >
    where
        PrincipalIdentityBinding: ApplicationIdentityScalarValueBinding<Value = PrincipalIdentity>,
        PrincipalIdentity: 'static,
    {
        let binding = installed.binding();
        let denied = |reason| {
            resolution_denial(
                WorthQueryPrincipalResolutionDenialKind::Refused(reason),
                binding,
            )
        };
        let runtime = self.application().execution();
        let graph = runtime
            .primary_graph()
            .ok_or_else(|| denied(PrincipalRefusal::PrimaryGraphNotInstalled))?;
        let graph_layout = graph.layout_ref();
        let subject = graph_layout
            .global_principal_subject(binding)
            .filter(|subject| Some(subject.global_binding.as_str()) == installed.global_source())
            .ok_or_else(|| denied(PrincipalRefusal::BindingNotInstalled))?;
        if graph.binding_identity() != installed.binding_identity() {
            return Err(denied(PrincipalRefusal::ForeignRuntime));
        }
        let source = self
            .application()
            .global_principals
            .get()
            .ok_or_else(|| denied(PrincipalRefusal::BindingNotInstalled))?;
        let (principal, revision) =
            source.resolve_current(execution, &subject.global_binding, external, mode)?;
        let principal_identity = installed
            .decode_principal_identity(&principal.identity)
            .map_err(|_| denied(PrincipalRefusal::StalePrincipalProof))?;
        let locator = graph_layout
            .field_locator(&subject.entity, &subject.aspect, &subject.field)
            .ok_or_else(|| denied(PrincipalRefusal::BindingNotInstalled))?;
        let snapshot = self.request_basis().application_basis().snapshot_handle();
        let branch_subject = native.with_runtime(
            graph,
            execution,
            || denied(PrincipalRefusal::ForeignRuntime),
            |relational| {
                let basis = IdentityBasis {
                    execution,
                    relational,
                    snapshot,
                    basis: self.product().relational_basis(),
                };
                let entity = basis.global_grant_subject(
                    graph_layout,
                    subject,
                    &principal.identity,
                    binding,
                    mode,
                )?;
                let application = self.application();
                let outside = || denied(PrincipalRefusal::OutsideForkCeiling);
                if let Some(ceiling) = application
                    .fork_ceiling(relational, snapshot, binding)
                    .map_err(|_| outside())?
                {
                    let production = ceiling.production_identities(execution);
                    let production_subject = production
                        .global_grant_subject(
                            graph_layout,
                            subject,
                            &principal.identity,
                            binding,
                            mode,
                        )
                        .map_err(|_| outside())?;
                    if production_subject != entity {
                        return Err(outside());
                    }
                    for forker in ceiling.environment().forkers() {
                        production
                            .principal_of_kind(application, forker, subject.kind)?
                            .ok_or_else(outside)?;
                    }
                }
                Ok(entity)
            },
        )?;
        Ok(WorthQueryResolvedPrincipalEvidence {
            principal_entity_id: branch_subject,
            principal_identity,
            binding_identity: graph.binding_identity().clone(),
            runtime_authority: runtime.authority_identity(),
            binding: binding.to_owned(),
            mapping_entity_id: principal.mapping,
            target_relation_id: principal.relation,
            freshness: principal.freshness,
            examined_candidate_count: principal.examined,
            resolution_snapshot: None,
            global: Some(GlobalPrincipalCurrentness::new(
                source.world.clone(),
                revision,
                branch_subject,
                subject.kind,
                locator.clone(),
                principal.identity,
            )),
        })
    }
}
