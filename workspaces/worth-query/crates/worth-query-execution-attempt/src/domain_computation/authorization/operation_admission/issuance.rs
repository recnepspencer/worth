//! Issue one operation brand from the installed contract and its observed admission.

use std::fmt::{self, Write};

use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryRequestInterruption, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_operation::ApplicationSharedInput;
use worth_query_execution_lineage::facade::primary_graph::request_context::operation_scope_binding::describe_admitted_scope;
use worth_query_installation::facade::{
    WorthQueryCanonicalWorkEvidence, WorthQueryCanonicalWorkPhases,
    WorthQueryCompiledApplicationOperationContracts, WorthQueryInstalledApplicationOperation,
    WorthQueryInstalledApplicationOperationAuthorization as InstalledMode,
};

use super::original_input::retain_original_scope;
use super::{
    BrandTag, ErasedAuthorizationBasis, WorthQueryAdmittedApplicationOperation,
    WorthQueryAdmittedOperation, WorthQueryAdmittedOperationData,
    WorthQueryOperationAdmissionIdentity, RESOURCE_LABEL,
};
use crate::domain_computation::authorization::WorthQueryRetainedAuthorizationDecisionFacts as Facts;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationEntityIdentity, WorthQueryApplicationSnapshotLease,
    WorthQueryBoundMutationPreconditions,
};
use crate::domain_computation::provider_session::WorthQueryManagedGraphWorkSession;
use crate::domain_computation::runtime_time::WorthQueryRuntimeClock;
use crate::domain_computation::WorthQueryProviderSessionControlStopKind;
use worth_query_execution_contracts::facade::{
    WorthQueryOperationAuthorizationDenialKind as DenialKind,
    WorthQueryOperationAuthorizationRefusalKind as Refusal,
};
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial as Denial;

/// Inputs from the graph-work owner and the installed operation's decision path.
/// Attempt derives the operation record and checks the exact session and installed posture.
pub struct OperationAdmission<'a, Schema, Scope, Input> {
    pub scope: &'a WorthQueryApplicationEntityIdentity<Schema, Scope>,
    pub graph_work: WorthQueryManagedGraphWorkSession,
    pub authorization: Facts,
    pub registry: &'a crate::domain_computation::authorization::installed_policy::WorthQueryInstalledAuthorizationRegistry,
    pub preconditions: WorthQueryBoundMutationPreconditions,
    pub request: &'a WorthQueryRequestScope,
    pub clock: &'a WorthQueryRuntimeClock,
    /// A fork's own clock reading, which its operations are admitted at.
    /// Credentials stay judged on `clock`.
    pub environment_time: Option<worth_foundational::facade::CanonicalTimestamp>,
    pub identity: WorthQueryOperationAdmissionIdentity,
    pub resource_label: std::sync::Arc<str>,
    pub capability_input: Option<(ApplicationSharedInput<Input>, Option<[u8; 32]>, WorthQueryCanonicalWorkEvidence)>,
}

impl<Schema: 'static, Scope, Input> OperationAdmission<'_, Schema, Scope, Input> {
    fn validate_custody<Operation>(
        &self,
        installed: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
    ) -> Result<(&WorthQueryApplicationSnapshotLease, std::time::Instant), Denial> {
        let Self {
            scope,
            graph_work,
            authorization,
            request,
            clock,
            identity,
            resource_label,
            ..
        } = self;
        let subject = installed.operation();
        let inconsistent =
            || Denial::new(DenialKind::Refused(Refusal::InconsistentDecision), subject);
        let lease = graph_work
            .mutation_lease()
            .and_then(|lease| {
                lease
                    .as_any()
                    .downcast_ref::<WorthQueryApplicationSnapshotLease>()
            })
            .ok_or_else(inconsistent)?;
        let runtime_authority = graph_work.runtime_authority();
        let authentication = graph_work
            .authenticating_principal::<Schema>()
            .ok_or_else(inconsistent)?;
        if graph_work.binding() != installed.binding_identity()
            || graph_work.obligation() != installed.graph_obligations().identity()
            || graph_work.subject_authority() != installed.authority_identity()
            || graph_work.entity_access_context() != Some(scope.entity_id())
            || scope.runtime_authority() != runtime_authority
            || scope.binding_identity() != installed.binding_identity()
            || !authorization.belongs_to_session(graph_work.identity())
            || !authorization.admits_graph_principal(graph_work)
            || authentication.binding_identity() != installed.binding_identity()
            || graph_work.operation_resource_binding_identity() != Some(resource_label.as_ref())
            || authorization.signing_principal().as_ref() != authentication.identity()
            || !clock.admission_clock().same_clock(authentication.clock())
            || !matches_resource_label(resource_label, *identity)
        {
            return Err(inconsistent());
        }
        if let Some(interruption) = request.interruption() {
            use WorthQueryProviderSessionControlStopKind as Stop;
            let stop = match interruption {
                WorthQueryRequestInterruption::Cancelled => Stop::Cancelled,
                WorthQueryRequestInterruption::DeadlineExceeded => Stop::TimedOut,
            };
            return Err(Denial::new(DenialKind::Stopped(Err(stop)), subject));
        }
        if authentication.is_expired() {
            return Err(Denial::new(
                DenialKind::Refused(Refusal::ExpiredAuthentication),
                subject,
            ));
        }
        Ok((lease, authentication.valid_until()))
    }

    fn authorization_basis<Operation>(
        &self,
        installed: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        contracts: &WorthQueryCompiledApplicationOperationContracts,
        lease: &WorthQueryApplicationSnapshotLease,
    ) -> Result<
        (
            ErasedAuthorizationBasis,
            Result<
                worth_foundational::facade::CanonicalTimestamp,
                crate::domain_computation::runtime_time::WorthQueryRuntimeTimeDenial,
            >,
        ),
        Denial,
    > {
        let Self {
            scope,
            graph_work,
            authorization,
            registry,
            clock,
            capability_input,
            environment_time,
            ..
        } = self;
        let inconsistent = || Denial::inconsistent(installed.operation());
        match (authorization, contracts.authorization()) {
            (Facts::Principal(_), InstalledMode::Principal)
                if contracts.ability_requirements().is_empty()
                    && graph_work.capability_access_context().is_none()
                    && capability_input.is_none() =>
            {
                Ok((
                    ErasedAuthorizationBasis::Conventional,
                    clock.admission_timestamp(),
                ))
            }
            (Facts::Abilities { decisions, .. }, InstalledMode::Abilities)
                if !decisions.is_empty()
                    && decisions.len() == contracts.ability_requirements().len()
                    && graph_work.capability_access_context().is_none()
                    && capability_input.is_none()
                    && decisions.iter().zip(contracts.ability_requirements()).all(
                        |(fact, req)| {
                            let expected_scope = if let Some(path) = contracts.reading_scope_path()
                            {
                                let Some(related) = fact.resolved_reading_scope() else {
                                    return false;
                                };
                                if !related.matches(path, scope.entity_id(), lease.snapshot()) {
                                    return false;
                                }
                                related.entity()
                            } else if req.scope_entity() == scope.entity_name() {
                                scope.entity_id()
                            } else {
                                graph_work.principal()
                            };
                            fact.admits_conventional_operation(
                                registry,
                                req,
                                graph_work.principal(),
                                expected_scope,
                                Some(lease.snapshot()),
                            )
                        },
                    ) =>
            {
                Ok((
                    ErasedAuthorizationBasis::Conventional,
                    clock.admission_timestamp(),
                ))
            }
            (Facts::Capability(fact), InstalledMode::Capability)
                if capability_input.is_some()
                    && graph_work.capability_access_context()
                        == Some(fact.installed_capability_identity())
                    && fact.request().principal() == graph_work.principal()
                    && fact.request().resource() == scope.entity_id()
                    && fact.request().resource_entity() == scope.entity_name()
                    && registry
                        .capability_plan_by_identity(&fact.installed_capability_identity())
                        .is_some_and(|plan| {
                            plan.contract().operation() == installed.operation()
                                && plan.contract().input_type() == installed.input_type()
                                && plan.capability_authority_identity().as_ref()
                                    == fact.capability_authority_identity()
                        })
                    && fact.bridge_is_retained(registry.bridge()) =>
            {
                Ok((ErasedAuthorizationBasis::Capability, Ok(fact.sampled_at())))
            }
            _ => Err(inconsistent()),
        }
    }
}

impl<Schema: 'static, Operation, Input, Scope>
    WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>
{
    pub(crate) fn retain_admission(
        execution: &ExecutionRequest<'_, '_>,
        installed: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        admission: OperationAdmission<'_, Schema, Scope, Input>,
    ) -> Result<Self, Denial> {
        let (lease, authentication_valid_until) = admission.validate_custody(installed)?;
        let owner = lease.product().branch_identity().owner_identity();
        let contracts = installed.retain_compiled_contracts_for_admission();
        let (authorization_basis, admitted_at) =
            admission.authorization_basis(installed, &contracts, lease)?;
        let OperationAdmission {
            scope,
            graph_work,
            authorization,
            preconditions,
            request,
            identity,
            resource_label,
            capability_input,
            environment_time,
            ..
        } = admission;
        let subject = installed.operation();
        let runtime_authority = graph_work.runtime_authority();
        let (input, governed_input_identity, capability_work) = match capability_input {
            Some((input, identity, work)) => (Some(input), identity, work),
            None => (None, None, WorthQueryCanonicalWorkEvidence::zero()),
        };
        let original_scope = retain_original_scope(execution, scope, &contracts)?;
        let canonical_work = WorthQueryCanonicalWorkPhases::new(
            contracts.canonical_work(),
            preconditions.canonical_work().combine(capability_work),
            WorthQueryCanonicalWorkEvidence::zero(),
            WorthQueryCanonicalWorkEvidence::zero(),
            WorthQueryCanonicalWorkEvidence::zero(),
        );
        let operation_scope_binding = describe_admitted_scope(
            runtime_authority,
            installed.binding_identity(),
            installed.authority_identity(),
            graph_work.principal(),
            scope.entity_id(),
        );
        let data = WorthQueryAdmittedOperationData {
            runtime_authority,
            binding_identity: installed.binding_identity().clone(),
            operation: subject.to_owned(),
            operation_authority_identity: installed.authority_identity().into(),
            operation_authority_identity_bytes: installed.authority_identity_bytes(),
            operation_definition_identity: installed.definition_identity_bytes(),
            admission_identity: identity,
            resource_binding_identity: resource_label,
            operation_scope_binding,
            canonical_work,
            scope_entity_id: scope.entity_id(),
            scope_entity_kind: scope.entity_kind(),
            scope_entity_name: scope.entity_name().to_owned(),
            authentication_valid_until,
            request_scope: request.clone(),
            contracts,
            mutation_preconditions: preconditions,
            authorization: Some(authorization),
            governed_input_identity,
            original_input: None,
            original_scope,
            original_inspection_disclosure: None,
            authorization_basis,
            graph_work,
            source_partition_identity: None,
            source_expectation_kind: None,
            source_facts: Vec::new(),
            query_context: None,
            required_output_demand: None,
            admitted_at,
            environment_time,
        };
        let core = WorthQueryAdmittedOperation::retain_original(execution, owner, data)?;
        let tag = BrandTag::from_installed(runtime_authority, installed);
        Self::mint(core, tag, input)
    }
}

fn matches_resource_label(label: &str, identity: WorthQueryOperationAdmissionIdentity) -> bool {
    struct Compare<'a>(&'a str);
    impl Write for Compare<'_> {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            self.0 = self.0.strip_prefix(text).ok_or(fmt::Error)?;
            Ok(())
        }
    }
    let mut expected = Compare(label);
    write!(expected, "{RESOURCE_LABEL}{}", identity.raw()).is_ok() && expected.0.is_empty()
}
