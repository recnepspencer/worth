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
    ResolvedSubjectReach, SubjectReachBasis, SubjectReachCacheKey,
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

use super::super::prepared::{
    admit_asker_at, authorization, foreign_runtime, requirement_for, with_relational,
};
use super::super::{WorthQueryAbilityEligibilityDenial as Denial, WorthQueryEligibilityBasis};
use super::WorthQueryScopeEligibilityQuestion;
use crate::domain_computation::authorization::admission::admit_request;
use crate::domain_computation::authorization::fork_ceiling::{refused, CeilingSubject};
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
            &head,
            &execution,
            &binding,
            asker,
            request,
            &mut native,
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

    /// The scopes `principal` reaches at `selected`, narrowed by every fork
    /// ceiling over it exactly as a point check on each scope would be.
    pub(super) fn resolve_governed_subject_reach(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        selected: &WorthQuerySelectedProductOperation<'_, Schema>,
        retained: bool,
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
        let subject = requirement.policy();
        let snapshot = selected.application_basis().snapshot_handle().clone();
        let commit_id = selected
            .product()
            .observation()
            .basis()
            .relational_basis()
            .observation()
            .commit_id();
        let basis = if retained {
            SubjectReachBasis::Retained(commit_id)
        } else {
            SubjectReachBasis::Head
        };
        with_relational(self, execution, native, subject, |_, relational| {
            let reach_at = |snapshot: &SnapshotHandle, basis, commit_id, principal| {
                self.subject_reach_at(
                    execution,
                    relational,
                    installed,
                    subject,
                    (snapshot, basis, commit_id),
                    principal,
                )
            };
            let base = reach_at(&snapshot, basis, commit_id, principal)?;
            if base.scopes.is_empty() {
                return Ok(base);
            }
            let Some(ceiling) = self.fork_ceiling(relational, &snapshot, subject)? else {
                return Ok(base);
            };
            let mut within = (*base.scopes).clone();
            let mut reused_cache = base.reused_cache;
            let kind = installed.principal_kind();
            let held = ceiling.require(execution, self, kind, subject, |site, who| {
                let (live, commit_id) = ceiling.basis_of(site).ok_or_else(|| refused(subject))?;
                let basis = if live {
                    SubjectReachBasis::Head
                } else {
                    SubjectReachBasis::Retained(commit_id)
                };
                let judged = match who {
                    CeilingSubject::Acting => principal,
                    CeilingSubject::Forker(forker) => forker,
                };
                let reach = reach_at(site, basis, commit_id, judged)?;
                reused_cache &= reach.reused_cache;
                // A scope that is the acting principal itself is judged on the
                // judged principal, as a point check does.
                within.retain(|scope| {
                    let scope = if *scope == principal { &judged } else { scope };
                    reach.scopes.contains(scope)
                });
                Ok(!within.is_empty())
            });
            match held {
                Ok(()) => {}
                Err(denial)
                    if denial.kind() == AuthDenialKind::Refused(AuthRefusal::ForkCeiling) =>
                {
                    within.clear();
                }
                Err(denial) => return Err(denial),
            }
            Ok(ResolvedSubjectReach {
                scopes: Arc::new(within),
                reused_cache,
            })
        })
    }

    /// The installed policy's reach set for `principal` at one basis.
    fn subject_reach_at(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        relational: &RelationalRuntime,
        installed: &WorthQueryInstalledAuthorizationPolicy,
        subject: &str,
        (snapshot, basis, commit_id): (&SnapshotHandle, SubjectReachBasis, Option<CommitId>),
        principal: EntityId,
    ) -> Result<ResolvedSubjectReach, WorthQueryOperationAuthorizationDenial> {
        let key = SubjectReachCacheKey {
            correspondence: installed.correspondence(),
            branch: Arc::from(snapshot.branch_id().0.as_str()),
            basis,
            principal,
        };
        let cache = self.runtime.authorization.subject_reach_cache();
        cache.resolve(execution, relational, key, commit_id, || {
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
                WorthQueryOperationAuthorizationDenial::invalid_authorization_plan(subject, cause)
            })?;
            relational
                .observe_subject_reach(plan, execution)
                .map_err(|cause| {
                    WorthQueryOperationAuthorizationDenial::relational_observation_rejected(
                        subject, cause,
                    )
                })
        })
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

    /// The distinct `field` keys of the live `scopes`, ascending. Only
    /// reachable entities are read, so the keys say nothing about any scope
    /// the principal cannot reach.
    pub(super) fn reachable_scope_keys<Field: RecordSelection>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        selected: &WorthQuerySelectedProductOperation<'_, Schema>,
        field: Field,
        request: &WorthQueryRequestScope,
        scopes: &BTreeSet<EntityId>,
        native: &mut ApplicationQueryNativeAccess<'_>,
    ) -> Result<Vec<Field::Value>, Denial>
    where
        Field::Value: Ord,
    {
        let column = selected.record_selection(field).map_err(Denial::Scope)?;
        let aspect = column.recipe().locus().aspect();
        let snapshot = selected.application_basis().snapshot_handle().clone();
        let keys = with_relational(
            self,
            execution,
            native,
            field.entity(),
            |graph, relational| {
                let Some(locator) =
                    graph
                        .layout_ref()
                        .field_locator(field.entity(), aspect, field.field())
                else {
                    return Ok(None);
                };
                let [field_key] = locator.field_path().fields() else {
                    return Ok(None);
                };
                let aspect_key = locator.aspect().aspect_key().clone();
                let projection = ProjectionAspectScope::from_requirements([
                    ProjectionAspectRequirement::fields(aspect_key.clone(), [field_key.clone()]),
                ]);
                let Some(view) = relational.read_truth().project_snapshot(&snapshot) else {
                    return Err(foreign_runtime(field.entity()));
                };
                let mut keys = Vec::with_capacity(scopes.len());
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
                                let value = record
                                    .observe_aspect_field(&aspect_key, field_key)?
                                    .value()?;
                                <Field::Binding as ApplicationReadableScalarValueBinding>::decode(
                                    value,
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
                    keys.extend(decoded);
                }
                Ok(Some(keys))
            },
        )?;
        let mut keys = keys.ok_or_else(|| {
            Denial::Scope(WorthQueryEntityResolutionDenial::new(
                WorthQueryEntityResolutionDenialKind::Refused(
                    WorthQueryEntityResolutionRefusalKind::FieldNotInstalled,
                ),
                field.field(),
            ))
        })?;
        keys.sort();
        keys.dedup();
        Ok(keys)
    }
}
