//! Cached governed subject-reach resolution and narrow field decoding for
//! batch scope eligibility and branch-pruned list scoping.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_declaration::facade::application_schema::{
    ApplicationBindingContext, ApplicationReadableScalarValueBinding, ApplicationSchema,
};
use worth_query_execution_attempt::facade::domain_computation::authorization::subject_reach_cache::{
    ResolvedSubjectReach, SubjectReachCacheKey,
};
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_execution_runtime::facade::ports::{
    AdvancementPhaseInternalPort as _, ProductBranchLeaseInternalPort as _,
};
use worth_query_installation::facade::WorthQueryInstalledAbilityRequirement;
use worth_relational::facade::authorization::{
    RelationalAuthorizationObservationDenial, RelationalAuthorizationSubjectReachPlan,
};
use worth_relational::facade::history::CommitId;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::runtime::{
    ProjectionAspectRequirement, ProjectionAspectScope, RelationalRuntime,
};
use worth_relational::facade::snapshots::SnapshotHandle;
use worth_relational::facade::storage::RecordLifecycleState;

use super::super::prepared::{admit_asker_at, authorization, foreign_runtime, requirement_for};
use super::super::{
    WorthQueryAbilityEligibilityDenial as Denial, WorthQueryEligibilityBasis,
};
use super::WorthQueryScopeEligibilityQuestion;
use crate::domain_computation::authorization::admission::admit_request;
use crate::domain_computation::authorization::fork_ceiling::CeilingSubject;
use crate::domain_computation::authorization::installed_policy::{
    BridgeRuleBinding, WorthQueryInstalledAuthorizationPolicy,
};
use crate::domain_computation::authorization::{
    bridge_authorization_binding_identity, WorthQueryOperationAuthorizationDenial,
    WorthQueryOperationAuthorizationDenialKind as AuthDenialKind,
    WorthQueryOperationAuthorizationRefusalKind as AuthRefusal,
};
use crate::domain_computation::primary_graph::application_query::ApplicationQueryNativeAccess;
use crate::domain_computation::primary_graph::resolution::WorthQueryCandidatePrincipalRefusal;
use crate::domain_computation::primary_graph::{
    WorthQueryAdvancementPhase, WorthQueryEntityResolutionDenial,
    WorthQueryEntityResolutionDenialKind, WorthQueryEntityResolutionRefusalKind,
    WorthQueryPrimaryGraphApplicationRuntime, WorthQuerySelectedProductOperation,
};

pub(super) enum ResolvedAsker {
    Admitted(EntityId),
    Refused(WorthQueryCandidatePrincipalRefusal),
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub(super) fn prepare_scope_reach<'a, Context, Ability, Field>(
        &'a self,
        phase: &'a WorthQueryAdvancementPhase<'a>,
        basis: WorthQueryEligibilityBasis<'_>,
        asker: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
    ) -> Result<
        (
            ExecutionRequest<'a, 'a>,
            WorthQuerySelectedProductOperation<'a, Schema>,
            Option<WorthQuerySelectedProductOperation<'a, Schema>>,
            &'a WorthQueryInstalledAbilityRequirement,
            ResolvedAsker,
            ApplicationQueryNativeAccess<'a>,
        ),
        Denial,
    >
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
    {
        let ability = question.ability();
        let execution = phase
            .execution_request_for(&self.runtime.product_runtime)
            .map_err(|cause| {
                Denial::Authorization(WorthQueryOperationAuthorizationDenial::foreign_phase(
                    ability.ability(),
                    cause,
                ))
            })?;
        admit_request(request, ability.ability()).map_err(Denial::Authorization)?;
        let (head, pinned) = self.select_eligibility_bases(&execution, basis)?;
        let binding = self
            .installed_schema()
            .principal_binding(Context::principal_binding())
            .map_err(Denial::PrincipalBinding)?;
        let requirement = requirement_for::<Schema, Context>(self, &binding, ability)?;
        let mut native = ApplicationQueryNativeAccess::acquire();
        let admitted = match admit_asker_at::<Schema, Context>(
            &head, &execution, &binding, asker, request, &mut native,
        ) {
            Ok(admitted) => admitted,
            Err(denial) if pinned.is_some() => return Err(Denial::Asker(denial)),
            Err(denial) => {
                let refusal = WorthQueryCandidatePrincipalRefusal::of(denial.kind())
                    .ok_or(Denial::Asker(denial))?;
                return Ok((
                    execution,
                    head,
                    pinned,
                    requirement,
                    ResolvedAsker::Refused(refusal),
                    native,
                ));
            }
        };
        let resolved = match &pinned {
            Some(subject) => match subject
                .resolve_candidate_principal_with_native_access(
                    &execution,
                    &binding,
                    asker.identity(),
                    &mut native,
                )
                .map_err(Denial::Candidate)?
            {
                Ok(id) => ResolvedAsker::Admitted(id),
                Err(refusal) => ResolvedAsker::Refused(refusal),
            },
            None => ResolvedAsker::Admitted(admitted.principal_entity_id()),
        };
        Ok((execution, head, pinned, requirement, resolved, native))
    }

    pub(super) fn resolve_governed_subject_reach(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        selected: &WorthQuerySelectedProductOperation<'_, Schema>,
        principal: EntityId,
        requirement: &WorthQueryInstalledAbilityRequirement,
        native: &mut ApplicationQueryNativeAccess<'_>,
    ) -> Result<ResolvedSubjectReach, Denial> {
        let installed = self
            .runtime
            .authorization
            .policy(requirement)
            .map_err(Denial::Authorization)?;
        self.validate_installed_reach_policy(installed, requirement)?;
        let graph = self
            .runtime
            .primary_graph()
            .ok_or_else(|| authorization(AuthRefusal::ForeignRuntime, requirement.policy()))?;
        let snapshot = selected.application_basis().snapshot_handle().clone();
        let commit_id = selected
            .product()
            .observation()
            .basis()
            .relational_basis()
            .observation()
            .commit_id();
        native
            .with_runtime(
                graph,
                execution,
                || foreign_runtime(requirement.policy()),
                |relational| {
                    let base = self.cached_subject_reach(
                        execution,
                        relational,
                        installed,
                        requirement,
                        &snapshot,
                        commit_id,
                        principal,
                    )?;
                    if base.scopes.is_empty() {
                        return Ok(base);
                    }
                    let Some(ceiling) =
                        self.fork_ceiling(relational, &snapshot, requirement.policy())?
                    else {
                        return Ok(base);
                    };
                    let mut intersected: BTreeSet<EntityId> = (*base.scopes).clone();
                    let mut all_reused = base.reused_cache;
                    ceiling.each_site(
                        execution,
                        self,
                        installed.principal_kind(),
                        requirement.policy(),
                        |c_snapshot, c_commit, who| {
                            if intersected.is_empty() {
                                return Ok(());
                            }
                            let who_id = match who {
                                CeilingSubject::Acting => principal,
                                CeilingSubject::Forker(forker) => forker,
                            };
                            let other = self.cached_subject_reach(
                                execution,
                                relational,
                                installed,
                                requirement,
                                c_snapshot,
                                c_commit,
                                who_id,
                            )?;
                            all_reused &= other.reused_cache;
                            intersected.retain(|id| other.scopes.contains(id));
                            Ok(())
                        },
                    )?;
                    Ok(ResolvedSubjectReach {
                        short_circuited_empty: intersected.is_empty(),
                        scopes: Arc::new(intersected),
                        evaluation_mode: base.evaluation_mode,
                        reused_cache: all_reused,
                    })
                },
            )
            .map_err(Denial::Authorization)
    }

    #[allow(clippy::too_many_arguments)]
    fn cached_subject_reach(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        relational: &RelationalRuntime,
        installed: &WorthQueryInstalledAuthorizationPolicy,
        requirement: &WorthQueryInstalledAbilityRequirement,
        snapshot: &SnapshotHandle,
        commit_id: Option<CommitId>,
        principal: EntityId,
    ) -> Result<ResolvedSubjectReach, WorthQueryOperationAuthorizationDenial> {
        let key = SubjectReachCacheKey {
            correspondence: installed.correspondence(),
            branch: Arc::from(snapshot.branch_id().0.as_str()),
            principal,
        };
        let cache = self.runtime.authorization.subject_reach_cache();
        if let Some(hit) = cache.probe(execution, relational, &key, snapshot, commit_id) {
            return Ok(hit);
        }
        let (allow_paths, deny_paths) = installed.split_allow_deny_paths();
        let plan = RelationalAuthorizationSubjectReachPlan::try_new(
            snapshot.clone(),
            principal,
            installed.principal_kind(),
            installed.scope_kind(),
            allow_paths,
            deny_paths,
        )
        .map_err(|cause| {
            WorthQueryOperationAuthorizationDenial::invalid_authorization_plan(
                requirement.policy(),
                cause,
            )
        })?;
        let observed = relational.observe_subject_reach(plan, execution).map_err(|cause| {
            WorthQueryOperationAuthorizationDenial::relational_observation_rejected(
                requirement.policy(),
                cause,
            )
        })?;
        Ok(cache.insert(key, &observed, commit_id))
    }

    fn validate_installed_reach_policy(
        &self,
        installed: &WorthQueryInstalledAuthorizationPolicy,
        requirement: &WorthQueryInstalledAbilityRequirement,
    ) -> Result<(), Denial> {
        let binding_identity = self.installed_schema().binding_identity();
        let matches = self
            .runtime
            .authorization
            .bridge()
            .matches_installed_policy(
                installed.correspondence(),
                &bridge_authorization_binding_identity(&binding_identity),
                requirement.ability(),
                requirement.scope_entity(),
                requirement.policy(),
                installed
                    .bridge_rule_bindings()
                    .iter()
                    .map(BridgeRuleBinding::rule),
            );
        if matches {
            Ok(())
        } else {
            Err(authorization(
                AuthRefusal::PolicyNotInstalled,
                requirement.policy(),
            ))
        }
    }

    pub(super) fn decode_reachable_scope_keys<Field: RecordSelection>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        selected: &WorthQuerySelectedProductOperation<'_, Schema>,
        field: Field,
        request: &WorthQueryRequestScope,
        scopes: &BTreeSet<EntityId>,
        native: &mut ApplicationQueryNativeAccess<'_>,
    ) -> Result<Vec<Field::Value>, Denial> {
        let column = selected.record_selection(field).map_err(Denial::Scope)?;
        let locus = column.recipe().locus();
        let graph = self.runtime.primary_graph().ok_or_else(|| {
            Denial::Scope(WorthQueryEntityResolutionDenial::new(
                WorthQueryEntityResolutionDenialKind::Refused(
                    WorthQueryEntityResolutionRefusalKind::PrimaryGraphNotInstalled,
                ),
                field.entity(),
            ))
        })?;
        let locator = graph
            .layout_ref()
            .field_locator(field.entity(), locus.aspect(), field.field())
            .ok_or_else(|| {
                Denial::Scope(WorthQueryEntityResolutionDenial::new(
                    WorthQueryEntityResolutionDenialKind::Refused(
                        WorthQueryEntityResolutionRefusalKind::FieldNotInstalled,
                    ),
                    field.field(),
                ))
            })?;
        let aspect_key = locator.aspect().aspect_key().clone();
        let [field_key] = locator.field_path().fields() else {
            return Err(Denial::Scope(WorthQueryEntityResolutionDenial::new(
                WorthQueryEntityResolutionDenialKind::Refused(
                    WorthQueryEntityResolutionRefusalKind::FieldNotInstalled,
                ),
                field.field(),
            )));
        };
        let field_key = field_key.clone();
        let snapshot = selected.application_basis().snapshot_handle().clone();
        let projection = ProjectionAspectScope::from_requirements([
            ProjectionAspectRequirement::fields(aspect_key.clone(), [field_key.clone()]),
        ]);
        native
            .with_runtime(
                graph,
                execution,
                || foreign_runtime(field.entity()),
                |relational| {
                    let Some(view) = relational.read_truth().project_snapshot(&snapshot) else {
                        return Err(WorthQueryOperationAuthorizationDenial::new(
                            AuthDenialKind::Refused(AuthRefusal::ForeignRuntime),
                            field.entity(),
                        ));
                    };
                    let mut values = Vec::with_capacity(scopes.len());
                    for &entity_id in scopes {
                        admit_request(request, field.field())?;
                        let decoded = view
                            .entity_record_with_projection_scope(
                                execution,
                                entity_id,
                                projection.clone(),
                                |record| {
                                    if record.lifecycle() != RecordLifecycleState::Live {
                                        return None;
                                    }
                                    let aspect_value = record
                                        .observe_aspect_field(&aspect_key, &field_key)?
                                        .value()?;
                                    <Field::Binding as ApplicationReadableScalarValueBinding>::decode(
                                        aspect_value,
                                    )
                                    .ok()
                                },
                            )
                            .map_err(|cause| {
                                WorthQueryOperationAuthorizationDenial::relational_observation_rejected(
                                    field.field(),
                                    RelationalAuthorizationObservationDenial::Execution(cause),
                                )
                            })?;
                        if let Some(value) = decoded {
                            values.push(value);
                        }
                    }
                    Ok(values)
                },
            )
            .map_err(Denial::Authorization)
    }
}
