//! Cached governed subject-reach resolution and narrow field decoding for
//! batch scope eligibility and branch-pruned list scoping.

use std::collections::BTreeSet;
use std::sync::Arc;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_declaration::facade::application_schema::{
    ApplicationBindingContext, ApplicationSchema,
};
use worth_query_execution_attempt::facade::domain_computation::authorization::subject_reach_cache::{
    ResolvedSubjectReach, SubjectReachBasis, SubjectReachCacheKey,
};
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_execution_runtime::facade::ports::{
    ProductBranchLeaseInternalPort as _,
};
use worth_query_installation::facade::WorthQueryInstalledAbilityRequirement;
use worth_relational::facade::authorization::{
    RelationalAuthorizationSubjectReachPlan,
};
use worth_relational::facade::history::CommitId;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;

use super::super::prepared::{admit_asker_at, requirement_for, with_relational};
use super::super::{WorthQueryAbilityEligibilityDenial as Denial, WorthQueryEligibilityBasis};
use super::WorthQueryScopeEligibilityQuestion;
use crate::domain_computation::authorization::admission::admit_request;
use crate::domain_computation::authorization::bridge_authorization_binding_identity;
use crate::domain_computation::authorization::fork_ceiling::{refused, CeilingSubject};
use crate::domain_computation::authorization::installed_policy::{
    BridgeRuleBinding, WorthQueryInstalledAuthorizationPolicy,
};
use crate::domain_computation::primary_graph::application_query::ApplicationQueryNativeAccess;
use crate::domain_computation::primary_graph::resolution::WorthQueryCandidatePrincipalRefusal;
use worth_query_execution_contracts::facade::{
    WorthQueryOperationAuthorizationDenialKind as AuthDenialKind,
    WorthQueryOperationAuthorizationRefusalKind as AuthRefusal,
};
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial;
use {
    crate::domain_computation::primary_graph::{
        WorthQueryPrimaryGraphApplicationRuntime, WorthQuerySelectedProductOperation,
    },
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

pub(super) enum ResolvedAsker {
    Admitted(EntityId),
    Refused(WorthQueryCandidatePrincipalRefusal),
}

#[derive(Clone)]
pub(crate) struct GovernedReach {
    pub(super) base: Arc<BTreeSet<EntityId>>,
    pub(super) ceilings: Vec<(EntityId, Arc<BTreeSet<EntityId>>)>,
    pub(super) reused_cache: bool,
    pub(super) principal: EntityId,
}

impl GovernedReach {
    pub(crate) fn shares_scope_facts(&self, other: &Self) -> bool {
        self.principal == other.principal
            && Arc::ptr_eq(&self.base, &other.base)
            && self.ceilings.len() == other.ceilings.len()
            && self.ceilings.iter().zip(&other.ceilings).all(
                |((left, scopes), (right, other_scopes))| {
                    left == right && Arc::ptr_eq(scopes, other_scopes)
                },
            )
    }

    pub(crate) fn retained_ceiling_bytes(&self) -> Option<u64> {
        self.ceilings
            .len()
            .checked_mul(size_of::<(EntityId, Arc<BTreeSet<EntityId>>)>())
            .and_then(|bytes| u64::try_from(bytes).ok())
    }

    pub(crate) fn scopes(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.base
            .iter()
            .copied()
            .filter(|&scope| self.allows_scope(scope))
    }

    pub(crate) fn contains(&self, scope: EntityId) -> bool {
        self.base.contains(&scope) && self.allows_scope(scope)
    }

    pub(super) fn allows_scope(&self, scope: EntityId) -> bool {
        self.ceilings.iter().all(|(judged, scopes)| {
            scopes.contains(if scope == self.principal {
                judged
            } else {
                &scope
            })
        })
    }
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
    pub(super) fn resolve_governed_subject_reach(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        selected: &WorthQuerySelectedProductOperation<'_, Schema>,
        retained: bool,
        principal: EntityId,
        requirement: &WorthQueryInstalledAbilityRequirement,
        native: &mut ApplicationQueryNativeAccess<'_>,
    ) -> Result<Option<GovernedReach>, Denial> {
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
        with_relational(
            self,
            execution,
            native,
            requirement.policy(),
            |_, relational| {
                self.resolve_governed_subject_reach_at(
                    execution,
                    relational,
                    (&snapshot, retained, commit_id),
                    principal,
                    requirement,
                )
            },
        )
    }

    pub(crate) fn resolve_governed_subject_reach_at(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        relational: &RelationalRuntime,
        (snapshot, retained, commit_id): (&SnapshotHandle, bool, Option<CommitId>),
        principal: EntityId,
        requirement: &WorthQueryInstalledAbilityRequirement,
    ) -> Result<Option<GovernedReach>, WorthQueryOperationAuthorizationDenial> {
        let installed = self.authorization.policy(requirement)?;
        self.validate_installed_reach_policy(installed, requirement)?;
        let subject = requirement.policy();
        let basis = if retained {
            SubjectReachBasis::Retained(commit_id)
        } else {
            SubjectReachBasis::Head
        };
        {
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
            let base = reach_at(snapshot, basis, commit_id, principal)?;
            let mut governed = GovernedReach {
                base: base.scopes,
                ceilings: Vec::new(),
                reused_cache: base.reused_cache,
                principal,
            };
            if governed.base.is_empty() {
                return Ok(Some(governed));
            }
            let Some(ceiling) = self.fork_ceiling(relational, snapshot, subject)? else {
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
        }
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

    fn validate_installed_reach_policy(
        &self,
        installed: &WorthQueryInstalledAuthorizationPolicy,
        requirement: &WorthQueryInstalledAbilityRequirement,
    ) -> Result<(), WorthQueryOperationAuthorizationDenial> {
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
            Err(WorthQueryOperationAuthorizationDenial::new(
                AuthDenialKind::Refused(AuthRefusal::PolicyNotInstalled),
                requirement.policy(),
            ))
        }
    }
}
