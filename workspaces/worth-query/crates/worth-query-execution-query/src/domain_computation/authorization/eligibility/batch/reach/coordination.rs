use super::super::super::prepared::admit_asker_at;
use super::super::super::prepared::authorization;
use super::super::super::prepared::requirement_for;
use super::super::super::prepared::with_relational;
use super::super::super::WorthQueryAbilityEligibilityDenial as Denial;
use super::super::super::WorthQueryEligibilityBasis;
use super::super::WorthQueryScopeEligibilityQuestion;
use super::*;
use crate::domain_computation::authorization::admission::admit_request;
use crate::domain_computation::authorization::bridge_authorization_binding_identity;
use crate::domain_computation::authorization::fork_ceiling::refused;
use crate::domain_computation::authorization::fork_ceiling::CeilingSubject;
use crate::domain_computation::authorization::installed_policy::BridgeRuleBinding;
use crate::domain_computation::authorization::installed_policy::WorthQueryInstalledAuthorizationPolicy;
use crate::domain_computation::primary_graph::application_query::ApplicationQueryNativeAccess;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::primary_graph::WorthQuerySelectedProductOperation;
use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_declaration::facade::application_schema::ApplicationBindingContext;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_attempt::facade::domain_computation::authorization::subject_reach_cache::ResolvedSubjectReach;
use worth_query_execution_attempt::facade::domain_computation::authorization::subject_reach_cache::SubjectReachBasis;
use worth_query_execution_attempt::facade::domain_computation::authorization::subject_reach_cache::SubjectReachCacheKey;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind as AuthDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthRefusal;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;
use worth_query_installation::facade::WorthQueryInstalledAbilityRequirement;
use worth_relational::facade::authorization::RelationalAuthorizationSubjectReachPlan;
use worth_relational::facade::history::CommitId;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub(in crate::domain_computation::authorization::eligibility::batch) fn prepare_scope_reach<
        'a,
        Context,
        Ability,
        Field,
    >(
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
        let execution = execution_request_for(phase, &self.product_runtime).map_err(|cause| {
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
    pub(in crate::domain_computation::authorization::eligibility::batch) fn resolve_governed_subject_reach(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        selected: &WorthQuerySelectedProductOperation<'_, Schema>,
        retained: bool,
        principal: EntityId,
        requirement: &WorthQueryInstalledAbilityRequirement,
        native: &mut ApplicationQueryNativeAccess<'_>,
    ) -> Result<Option<GovernedReach>, Denial> {
        let installed = self
            .authorization
            .policy(requirement)
            .map_err(Denial::Authorization)?;
        self.validate_installed_reach_policy(installed, requirement)?;
        let subject = requirement.policy();
        let snapshot = selected
            .request_basis()
            .application_basis()
            .snapshot_handle()
            .clone();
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
            let mut governed = GovernedReach {
                base: base.scopes,
                ceilings: Vec::new(),
                reused_cache: base.reused_cache,
                principal,
            };
            if governed.base.is_empty() {
                return Ok(Some(governed));
            }
            let Some(ceiling) = self.fork_ceiling(relational, &snapshot, subject)? else {
                return Ok(Some(governed));
            };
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
                governed.reused_cache &= reach.reused_cache;
                let nonempty = !reach.scopes.is_empty();
                governed.ceilings.push((judged, reach.scopes));
                Ok(nonempty)
            });
            match held {
                Ok(()) => Ok(Some(governed)),
                Err(denial)
                    if denial.kind() == AuthDenialKind::Refused(AuthRefusal::ForkCeiling) =>
                {
                    Ok(None)
                }
                Err(denial) => Err(denial),
            }
        })
    }

    /// The installed policy's reach set for `principal` at one basis.
    pub(super) fn subject_reach_at(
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
        let cache = self.authorization.subject_reach_cache();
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

    pub(super) fn validate_installed_reach_policy(
        &self,
        installed: &WorthQueryInstalledAuthorizationPolicy,
        requirement: &WorthQueryInstalledAbilityRequirement,
    ) -> Result<(), Denial> {
        let binding_identity = self.installed_schema().binding_identity();
        let matches = self.authorization.bridge().matches_installed_policy(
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
}
