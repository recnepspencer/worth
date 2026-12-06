//! Current operation observation and retained-decision construction.

use super::requirement_observation::OperationScope;
use super::{
    validation::denial, WorthQueryConventionalAuthorizationObservation,
    WorthQueryObservedConventionalOperation,
};
use crate::domain_computation::authorization::{
    WorthQueryPrincipalCurrentnessDependency, WorthQueryRetainedAuthorizationDecisionFacts,
};
use crate::domain_computation::primary_graph::{
    validate_freshness_at_snapshot, WorthQueryApplicationEntityIdentity,
    WorthQueryAuthenticatedPrincipal, WorthQueryPrimaryGraphApplicationRuntime,
    WorthQueryPrincipalResolutionMode,
};
use std::sync::Arc;
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentityBinding;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_lineage::facade::authorization::reading_scope::{
    ReadingScopeRequest, ResolveReadingScope,
};
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial;
use worth_query_installation::facade::{
    ApplicationScalarValueBinding, ApplicationSchema, WorthQueryInstalledApplicationOperation,
    WorthQueryInstalledApplicationOperationAuthorization,
};
use worth_relational::facade::runtime::{
    RelationalAppliedCandidateReadIdentity, RelationalPinnedRead,
};

pub(crate) enum OperationScopeObservation<'a> {
    Current,
    Reading(ResolveReadingScope),
    Applied {
        before: &'a RelationalPinnedRead,
        candidate: &'a RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
        resolve_reading: Option<ResolveReadingScope>,
    },
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn observe_operation_authorization<
        Principal,
        PrincipalIdentity,
        Operation,
        Input,
        Scope,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        principal: &WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
        scope_identity: &WorthQueryApplicationEntityIdentity<Schema, Scope>,
        operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        graph_work: &crate::domain_computation::provider_session::WorthQueryManagedGraphWorkSession,
    ) -> Result<WorthQueryRetainedAuthorizationDecisionFacts, WorthQueryOperationAuthorizationDenial>
    {
        self.observe_operation_authorization_with_scope(
            execution,
            principal,
            scope_identity,
            operation,
            graph_work,
            OperationScopeObservation::Current,
        )
    }

    pub(crate) fn observe_operation_authorization_with_scope<
        Principal,
        PrincipalIdentity,
        Operation,
        Input,
        Scope,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        principal: &WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
        scope_identity: &WorthQueryApplicationEntityIdentity<Schema, Scope>,
        operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        graph_work: &crate::domain_computation::provider_session::WorthQueryManagedGraphWorkSession,
        scope: OperationScopeObservation<'_>,
    ) -> Result<WorthQueryRetainedAuthorizationDecisionFacts, WorthQueryOperationAuthorizationDenial>
    {
        let inconsistent =
            || WorthQueryOperationAuthorizationDenial::inconsistent(operation.operation());
        let snapshot = graph_work
            .mutation_snapshot()
            .ok_or_else(inconsistent)?
            .clone();
        let handle = graph_work
            .mutation_lease()
            .and_then(|lease| {
                lease
                    .as_any()
                    .downcast_ref::<crate::domain_computation::primary_graph::WorthQueryApplicationSnapshotLease>()
            })
            .ok_or_else(inconsistent)?
            .handle()
            .clone();
        handle.with_runtime(execution, |relational| {
            self.observe_operation_borrowed_with_scope(
                execution,
                principal,
                scope_identity,
                operation.installed_view(),
                graph_work.identity(),
                relational,
                snapshot,
                scope,
            )?
            .retain_for(operation.installed_view())
        })
    }

    pub fn observe_current_operation_borrowed<Principal, PrincipalIdentity, Scope>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        principal: &WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
        scope_identity: &WorthQueryApplicationEntityIdentity<Schema, Scope>,
        operation: worth_query_installation::facade::InstalledOperationView<'_>,
        session_identity: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
        relational: &worth_relational::facade::runtime::RelationalRuntime,
        snapshot: worth_relational::facade::snapshots::SnapshotHandle,
    ) -> Result<WorthQueryObservedConventionalOperation, WorthQueryOperationAuthorizationDenial>
    {
        self.observe_operation_borrowed_with_scope(
            execution,
            principal,
            scope_identity,
            operation,
            session_identity,
            relational,
            snapshot,
            OperationScopeObservation::Current,
        )
    }

    fn observe_operation_borrowed_with_scope<Principal, PrincipalIdentity, Scope>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        principal: &WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
        scope_identity: &WorthQueryApplicationEntityIdentity<Schema, Scope>,
        operation: worth_query_installation::facade::InstalledOperationView<'_>,
        session_identity: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
        relational: &worth_relational::facade::runtime::RelationalRuntime,
        snapshot: worth_relational::facade::snapshots::SnapshotHandle,
        scope: OperationScopeObservation<'_>,
    ) -> Result<WorthQueryObservedConventionalOperation, WorthQueryOperationAuthorizationDenial>
    {
        let graph = self.primary_graph().ok_or_else(|| {
            denial(
                WorthQueryOperationAuthorizationDenialKind::Refused(
                    AuthorizationRefusal::ForeignRuntime,
                ),
                operation.operation(),
            )
        })?;

        let principal_layout = graph
            .layout()
            .principal_binding(principal.binding())
            .cloned()
            .ok_or_else(|| {
                denial(
                    WorthQueryOperationAuthorizationDenialKind::Refused(
                        AuthorizationRefusal::StalePrincipal,
                    ),
                    principal.binding(),
                )
            })?;
        let principal_currentness = WorthQueryPrincipalCurrentnessDependency::capture(
            session_identity,
            principal,
            &principal_layout,
        );
        let entity_resolution = graph.retain_entity_resolution_context();
        let expected_external_identity =
            WorthQueryExternalPrincipalIdentityBinding::encode(principal.external_identity())
                .map_err(|cause| {
                    WorthQueryOperationAuthorizationDenial::principal_encoding_rejected(
                        principal.binding(),
                        cause,
                    )
                })?;
        let decision_facts = {
            validate_freshness_at_snapshot(
                execution,
                relational,
                &snapshot,
                principal,
                &principal_layout,
                &expected_external_identity,
            )
            .map_err(|cause| {
                denial(
                    worth_query_execution_runtime::facade::principal_currentness(cause),
                    principal.binding(),
                )
            })?;
            let scope_present = match scope {
                OperationScopeObservation::Current | OperationScopeObservation::Reading(_) => {
                    entity_resolution
                        .at_snapshot(
                            relational,
                            &snapshot,
                            WorthQueryPrincipalResolutionMode::Ordinary,
                        )
                        .and_then(|truth| {
                            truth.validate_entity_freshness(execution, scope_identity)
                        })
                }
                OperationScopeObservation::Applied {
                    before, candidate, ..
                } => entity_resolution.validate_applied_identity(
                    execution,
                    before,
                    candidate,
                    scope_identity,
                ),
            };
            scope_present.map_err(|cause| {
                    match cause.kind() {
                        crate::domain_computation::primary_graph::WorthQueryEntityResolutionDenialKind::Stopped(cause) => {
                            worth_query_execution_runtime::facade::relational_read_denial(
                                cause,
                                scope_identity.entity_name(),
                            )
                        }
                        crate::domain_computation::primary_graph::WorthQueryEntityResolutionDenialKind::Refused(_) => {
                            denial(
                                WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::StaleScope),
                                scope_identity.entity_name(),
                            )
                        }
                    }
                })?;
            let ability_scope = if let Some(path) = operation.contracts().reading_scope_path() {
                let (resolve, candidate) = match scope {
                    OperationScopeObservation::Reading(resolve) => (resolve, None),
                    OperationScopeObservation::Applied {
                        candidate,
                        resolve_reading: Some(resolve),
                        ..
                    } => (resolve, Some(candidate)),
                    _ => {
                        return Err(WorthQueryOperationAuthorizationDenial::inconsistent(
                            operation.operation(),
                        ))
                    }
                };
                let related = resolve(ReadingScopeRequest {
                    execution,
                    runtime: relational,
                    snapshot: &snapshot,
                    graph: graph.layout(),
                    path,
                    root: scope_identity.entity_id(),
                    root_name: scope_identity.entity_name(),
                    candidate,
                })
                .map_err(|cause| reading_scope_refusal(cause, operation.operation()))?;
                OperationScope::Related(Arc::new(related))
            } else {
                OperationScope::Conventional(principal_layout.principal_kind)
            };
            self.observe_operation_authorization_requirements(
                execution,
                WorthQueryConventionalAuthorizationObservation {
                    session_identity,
                    relational,
                    snapshot,
                    principal,
                    scope_identity,
                    binding_identity: operation.binding_identity(),
                    requirements: operation.contracts().ability_requirements(),
                },
                ability_scope,
            )
            .map_err(|cause| {
                if operation.contracts().reading_scope_path().is_some() {
                    reading_scope_refusal(cause, operation.operation())
                } else {
                    cause
                }
            })
        }?;
        Ok(WorthQueryObservedConventionalOperation {
            session_identity,
            principal_currentness,
            decision_facts,
        })
    }
}

pub(crate) fn reading_scope_refusal(
    cause: WorthQueryOperationAuthorizationDenial,
    operation: &str,
) -> WorthQueryOperationAuthorizationDenial {
    match cause.kind() {
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::ScopeMismatch | AuthorizationRefusal::PermissionDenied,
        ) => denial(
            WorthQueryOperationAuthorizationDenialKind::Refused(
                AuthorizationRefusal::PermissionDenied,
            ),
            operation,
        ),
        _ => cause,
    }
}

pub trait ObservedConventionalOperationRuntimeExt: Sized {
    fn retain_for(
        self,
        operation: worth_query_installation::facade::InstalledOperationView<'_>,
    ) -> Result<WorthQueryRetainedAuthorizationDecisionFacts, WorthQueryOperationAuthorizationDenial>;
}

impl ObservedConventionalOperationRuntimeExt for WorthQueryObservedConventionalOperation {
    fn retain_for(
        self,
        operation: worth_query_installation::facade::InstalledOperationView<'_>,
    ) -> Result<WorthQueryRetainedAuthorizationDecisionFacts, WorthQueryOperationAuthorizationDenial>
    {
        use WorthQueryInstalledApplicationOperationAuthorization::{Abilities, Principal};

        let inconsistent = || {
            denial(
                WorthQueryOperationAuthorizationDenialKind::Refused(
                    AuthorizationRefusal::InconsistentDecision,
                ),
                operation.operation(),
            )
        };
        let requirements = operation.contracts().ability_requirements();
        let authorization = match operation.contracts().authorization() {
            Principal if requirements.is_empty() && self.decision_facts.is_empty() => {
                WorthQueryRetainedAuthorizationDecisionFacts::principal(self.principal_currentness)
            }
            Abilities
                if !requirements.is_empty() && self.decision_facts.len() == requirements.len() =>
            {
                WorthQueryRetainedAuthorizationDecisionFacts::abilities(
                    self.principal_currentness,
                    self.decision_facts,
                )
            }
            _ => return Err(inconsistent()),
        };
        if authorization.belongs_to_session(self.session_identity) {
            Ok(authorization)
        } else {
            Err(inconsistent())
        }
    }
}
