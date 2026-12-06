use super::principal_read_reuse::PrincipalReadKey;
use super::*;
use crate::domain_computation::primary_graph::resolution_denial::principal_index_currency_denial;
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionRefusalKind as PrincipalRefusal;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_query_installation::facade::WorthQueryInstalledApplicationQueryIdentity;

#[path = "selected_product/admitted.rs"]
pub mod admitted;
pub use admitted::WorthQueryCandidatePrincipalRefusal;
pub use admitted::WorthQueryIssuedSelectedPrincipal;

impl<Schema> super::super::WorthQuerySelectedProductOperation<'_, Schema>
where
    Schema: ApplicationSchema,
{
    pub fn resolve_authenticated_principal<
        Binding,
        Mapping,
        Principal,
        PrincipalIdentity,
        PrincipalIdentityBinding,
    >(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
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
    ) -> Result<
        WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
        WorthQueryPrincipalResolutionDenial,
    >
    where
        PrincipalIdentityBinding: ApplicationIdentityScalarValueBinding<Value = PrincipalIdentity>,
        PrincipalIdentity: 'static,
    {
        self.resolve_authenticated_principal_in_phase(
            phase,
            installed_binding,
            external,
            scope,
            mode,
            None,
        )
    }

    pub fn resolve_authenticated_principal_in_phase<
        Binding,
        Mapping,
        Principal,
        PrincipalIdentity,
        PrincipalIdentityBinding,
    >(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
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
        query: Option<&WorthQueryInstalledApplicationQueryIdentity>,
    ) -> Result<
        WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
        WorthQueryPrincipalResolutionDenial,
    >
    where
        PrincipalIdentityBinding: ApplicationIdentityScalarValueBinding<Value = PrincipalIdentity>,
        PrincipalIdentity: 'static,
    {
        let execution =
            execution_request_for(phase, &self.application().product_runtime).map_err(|_| {
                resolution_denial(
                    WorthQueryPrincipalResolutionDenialKind::Refused(
                        PrincipalRefusal::ForeignPhase,
                    ),
                    installed_binding.binding(),
                )
            })?;
        self.resolve_authenticated_principal_with_cache_key(
            &execution,
            installed_binding,
            external,
            scope,
            mode,
            query,
        )
    }

    pub fn resolve_authenticated_principal_with_request<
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
    ) -> Result<
        WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
        WorthQueryPrincipalResolutionDenial,
    >
    where
        PrincipalIdentityBinding: ApplicationIdentityScalarValueBinding<Value = PrincipalIdentity>,
        PrincipalIdentity: 'static,
    {
        self.resolve_authenticated_principal_with_cache_key(
            execution,
            installed_binding,
            external,
            scope,
            mode,
            None,
        )
    }

    fn resolve_authenticated_principal_with_cache_key<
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
        query: Option<&WorthQueryInstalledApplicationQueryIdentity>,
    ) -> Result<
        WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
        WorthQueryPrincipalResolutionDenial,
    >
    where
        PrincipalIdentityBinding: ApplicationIdentityScalarValueBinding<Value = PrincipalIdentity>,
        PrincipalIdentity: 'static,
    {
        if installed_binding.global_source().is_some() {
            return self.resolve_authenticated_principal_admitted(
                execution, installed_binding, external, scope, mode,
            );
        }
        validate_principal_clock(
            self.application().authorization_clock.admission_clock(),
            external.clock(),
            scope,
            installed_binding.binding(),
        )?;
        admit_resolution_request(scope, installed_binding.binding(), external.is_expired())?;
        self.require_principal_environment(external, installed_binding.binding())?;
        let runtime = self.application().execution();
        runtime
            .installed_packages()
            .validate_principal_binding(installed_binding)
            .map_err(|denial| {
                principal_binding_resolution_denial(denial.kind(), installed_binding.binding())
            })?;
        let (graph, layout) = principal_graph_binding(runtime, installed_binding.binding())?;
        if graph.binding_identity() != installed_binding.binding_identity()
            || external.binding_identity() != installed_binding.binding_identity()
        {
            return Err(resolution_denial(
                WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::ForeignRuntime),
                installed_binding.binding(),
            ));
        }
        let snapshot = self.request_basis().application_basis().snapshot_handle();
        let key = query
            .filter(|_| mode == WorthQueryPrincipalResolutionMode::Ordinary)
            .map(|query| PrincipalReadKey {
                head: self.product().observation(),
                query,
                binding: installed_binding.binding(),
                subject: external.identity(),
            });
        let handle = graph.integration_handle();
        let evidence = handle.with_runtime(execution, |relational| {
            handle
                .carry_primary_index_basis_for_basis(
                    execution,
                    relational,
                    self.product().relational_basis(),
                )
                .map_err(|denial| {
                    principal_index_currency_denial(denial, installed_binding.binding())
                })?;
            let cached = key
                .as_ref()
                .and_then(|key| self.application().principal_read_reuse.get(key))
                .filter(|_| self.reusable_principal_snapshot(relational));
            let (mapping, key) = match cached {
                Some(mapping) => (mapping, None),
                None => {
                    let expected_identity =
                        WorthQueryExternalPrincipalIdentityBinding::encode(external.identity())
                            .map_err(|_| {
                                resolution_denial(
                                    WorthQueryPrincipalResolutionDenialKind::Refused(
                                        PrincipalRefusal::StalePrincipalProof,
                                    ),
                                    installed_binding.binding(),
                                )
                            })?;
                    let mapping = resolve_at_snapshot(
                        relational,
                        execution,
                        snapshot,
                        &WorthQueryPrincipalSnapshotResolution {
                            binding: installed_binding.binding(),
                            layout,
                            expected_identity: &expected_identity,
                            mode,
                            runtime_authority: runtime.authority_identity(),
                            binding_identity: graph.binding_identity().clone(),
                        },
                    )?;
                    (mapping, key)
                }
            };
            let cache_entry = key.map(|key| (key, mapping.clone()));
            let resolved_on =
                (mode == WorthQueryPrincipalResolutionMode::Ordinary).then(|| snapshot.clone());
            let evidence = mapping.into_evidence(
                resolved_on,
                installed_binding.binding(),
                runtime.authority_identity(),
                graph.binding_identity(),
                |value| installed_binding.decode_principal_identity(value).ok(),
            )?;
            self.require_principal_ceiling(
                execution,
                relational,
                external,
                (installed_binding.binding(), layout),
                evidence.principal_entity_id,
            )?;
            if let Some((key, mapping)) = cache_entry {
                self.application()
                    .principal_read_reuse
                    .remember(key, mapping);
            }
            Ok(evidence)
        })?;
        validate_principal_clock(
            self.application().authorization_clock.admission_clock(),
            external.clock(),
            scope,
            installed_binding.binding(),
        )?;
        admit_resolution_request(scope, installed_binding.binding(), external.is_expired())?;
        Ok(WorthQueryAuthenticatedPrincipal::mint(external, evidence))
    }

    fn reusable_principal_snapshot(&self, runtime: &RelationalRuntime) -> bool {
        self.request_basis().application_basis().is_live_at(runtime)
            && self
                .application()
                .product_runtime
                .owner_ref()
                .observation_port()
                .while_product_branch_current(self.product().observation(), (), |(), _head| ())
                .is_ok()
    }

    pub fn validate_authenticated_principal<Principal, PrincipalIdentity>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        principal: &WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
        scope: &WorthQueryRequestScope,
    ) -> Result<(), WorthQueryPrincipalResolutionDenial> {
        let execution =
            execution_request_for(phase, &self.application().product_runtime).map_err(|_| {
                resolution_denial(
                    WorthQueryPrincipalResolutionDenialKind::Refused(
                        PrincipalRefusal::ForeignPhase,
                    ),
                    principal.binding(),
                )
            })?;
        self.validate_authenticated_principal_with_request(&execution, principal, scope)
    }

    pub fn validate_authenticated_principal_with_request<Principal, PrincipalIdentity>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        principal: &WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
        scope: &WorthQueryRequestScope,
    ) -> Result<(), WorthQueryPrincipalResolutionDenial> {
        validate_principal_clock(
            self.application().authorization_clock.admission_clock(),
            principal.clock(),
            scope,
            principal.binding(),
        )?;
        admit_resolution_request(scope, principal.binding(), principal.is_expired())?;
        let runtime = self.application().execution();
        if principal.runtime_authority() != runtime.authority_identity() {
            return Err(resolution_denial(
                WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::ForeignRuntime),
                principal.binding(),
            ));
        }
        let binding = principal.binding();
        let graph = super::principal_graph(runtime, binding)?;
        validate_current_schema_binding::<Schema>(
            runtime,
            graph.binding_identity(),
            principal.binding_identity(),
            binding,
        )?;
        let handle = graph.integration_handle();
        let snapshot = self.request_basis().application_basis().snapshot_handle();
        if let Some(global) = principal.global_currentness() {
            handle.with_runtime(execution, |relational| {
                global.validate(execution, relational, snapshot, binding)
            })?;
            return admit_resolution_request(scope, binding, principal.is_expired());
        }
        let layout = graph.layout_ref().principal_binding(binding).ok_or_else(|| {
            resolution_denial(
                WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::BindingNotInstalled),
                binding,
            )
        })?;
        let expected_identity =
            WorthQueryExternalPrincipalIdentityBinding::encode(principal.external_identity())
                .map_err(|_| {
                    resolution_denial(
                        WorthQueryPrincipalResolutionDenialKind::Refused(
                            PrincipalRefusal::StalePrincipalProof,
                        ),
                        principal.binding(),
                    )
                })?;
        handle.with_runtime(execution, |relational| {
            handle
                .carry_primary_index_basis_for_basis(
                    execution,
                    relational,
                    self.product().relational_basis(),
                )
                .map_err(|denial| principal_index_currency_denial(denial, principal.binding()))?;
            validate_freshness_at_snapshot(
                execution,
                relational,
                snapshot,
                principal,
                layout,
                &expected_identity,
            )
        })?;
        admit_resolution_request(scope, principal.binding(), principal.is_expired())
    }
}
