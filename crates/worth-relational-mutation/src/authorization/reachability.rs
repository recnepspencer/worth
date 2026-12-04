//! Every scope one principal reaches under an installed allow/deny policy,
//! computed in one pass over the policy's paths instead of one point check
//! per candidate scope.
use std::collections::BTreeSet;

use crate::contracts::identity::data::primitives::KindId;
use crate::contracts::identity::data::record_ids::EntityId;
use worth_relational_branch::internal_port::snapshots::data::SnapshotHandle;
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::view::VisibilityProjectionView;
use worth_relational_contracts::internal_port::schema::data::aspect_contracts::lowered_plan::AspectContractPlanCatalog;

use super::admission::{self, ObservationResult};
use super::evidence::RelationalAuthorizationPathDependencies;
use super::path_evaluation::admitted::{materialized, reach};
use super::path_evaluation::admitted::state::{Context, State};
use super::plan_validation::validate_path_for_kinds;
use super::{
    RelationalAuthorizationBudgetedObservationStop as Stop,
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationObservationCounters,
    RelationalAuthorizationObservationDenial, RelationalAuthorizationPathPlan,
    RelationalAuthorizationPlanDenial,
};

/// Validated plan for computing all scopes reachable by one principal under
/// an installed allow/deny policy in a single pass.
#[derive(Debug)]
pub struct RelationalAuthorizationSubjectReachPlan {
    snapshot: SnapshotHandle,
    principal: EntityId,
    principal_kind: KindId,
    scope_kind: KindId,
    allow_paths: Vec<RelationalAuthorizationPathPlan>,
    deny_paths: Vec<RelationalAuthorizationPathPlan>,
}

impl RelationalAuthorizationSubjectReachPlan {
    /// Deny paths require the transitive evaluator to establish saturation
    /// before a missing witness can contribute to a grant.
    pub fn try_new(
        snapshot: SnapshotHandle,
        principal: EntityId,
        principal_kind: KindId,
        scope_kind: KindId,
        allow_paths: impl IntoIterator<Item = RelationalAuthorizationPathPlan>,
        deny_paths: impl IntoIterator<Item = RelationalAuthorizationPathPlan>,
    ) -> Result<Self, RelationalAuthorizationPlanDenial> {
        let allow_paths: Vec<_> = allow_paths.into_iter().collect();
        let deny_paths: Vec<_> = deny_paths
            .into_iter()
            .map(RelationalAuthorizationPathPlan::requiring_complete_transitive)
            .collect();
        if allow_paths.is_empty() {
            return Err(RelationalAuthorizationPlanDenial::NoPaths);
        }
        for (index, path) in allow_paths.iter().chain(&deny_paths).enumerate() {
            validate_path_for_kinds(principal_kind, scope_kind, index, path)?;
        }
        Ok(Self {
            snapshot,
            principal,
            principal_kind,
            scope_kind,
            allow_paths,
            deny_paths,
        })
    }

    pub fn snapshot(&self) -> &SnapshotHandle {
        &self.snapshot
    }

    pub const fn principal(&self) -> EntityId {
        self.principal
    }

    pub const fn principal_kind(&self) -> KindId {
        self.principal_kind
    }

    pub const fn scope_kind(&self) -> KindId {
        self.scope_kind
    }

    pub fn allow_paths(&self) -> &[RelationalAuthorizationPathPlan] {
        &self.allow_paths
    }

    pub fn deny_paths(&self) -> &[RelationalAuthorizationPathPlan] {
        &self.deny_paths
    }
}

/// The snapshot-pinned set of scopes one principal reaches under one policy,
/// with the dependencies every path read.
#[derive(Debug)]
pub struct RelationalAuthorizationSubjectReach {
    snapshot: SnapshotHandle,
    principal: EntityId,
    scope_kind: KindId,
    reachable_scopes: BTreeSet<EntityId>,
    short_circuited_empty: bool,
    dependencies: RelationalAuthorizationPathDependencies,
    counters: RelationalAuthorizationObservationCounters,
}

impl RelationalAuthorizationSubjectReach {
    pub fn snapshot(&self) -> &SnapshotHandle {
        &self.snapshot
    }

    pub const fn principal(&self) -> EntityId {
        self.principal
    }

    pub const fn scope_kind(&self) -> KindId {
        self.scope_kind
    }

    pub fn scopes(&self) -> &BTreeSet<EntityId> {
        &self.reachable_scopes
    }

    pub fn contains(&self, scope: EntityId) -> bool {
        self.reachable_scopes.contains(&scope)
    }

    pub fn is_empty(&self) -> bool {
        self.reachable_scopes.is_empty()
    }

    /// True when no allow path reached any scope and deny paths were pruned.
    pub const fn short_circuited_empty(&self) -> bool {
        self.short_circuited_empty
    }

    pub fn dependencies(&self) -> &RelationalAuthorizationPathDependencies {
        &self.dependencies
    }

    pub const fn counters(&self) -> RelationalAuthorizationObservationCounters {
        self.counters
    }
}

/// Every allowed, undenied scope `plan.principal()` reaches, each path walked
/// forward with every read and allocation charged to `admission`. A point
/// check anchors on its scope but applies the same steps, so a scope is reached
/// here exactly when a point check on it would allow (point_check courts).
pub fn evaluate_subject_reach<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    aspect_plans: &AspectContractPlanCatalog,
    closures: &super::RelationalAuthorizationReachabilityIndexes,
    view: &VisibilityProjectionView,
    plan: &RelationalAuthorizationSubjectReachPlan,
    admission: &mut A,
) -> ObservationResult<RelationalAuthorizationSubjectReach, A> {
    admission::prepare(admission, 1, 0)?;
    let principal_live = view
        .read_exact_entity_state(execution, plan.principal(), |metadata, _| {
            metadata.kind_id == plan.principal_kind()
        })
        .map_err(admission::borrowed_denial)?
        .unwrap_or(false);
    if !principal_live {
        return Err(Stop::Native(
            RelationalAuthorizationObservationDenial::PrincipalUnavailableOrWrongKind,
        ));
    }
    let context = Context {
        aspect_plans,
        view,
        closures,
    };
    let mut counters = RelationalAuthorizationObservationCounters {
        entity_records_inspected: 1,
        reachability_fallbacks: closures
            .fallbacks(plan.allow_paths().iter().chain(plan.deny_paths())),
        ..Default::default()
    };
    let mut state = State::new(plan.principal(), &mut counters, admission)?;
    let allowed = reached_scopes(
        execution,
        &context,
        plan,
        plan.allow_paths(),
        None,
        &mut state,
    )?;
    // A principal no allow path reaches is denied everywhere; deny paths
    // cannot change that, so they are not read.
    let short_circuited_empty = allowed.is_empty();
    let denied = if short_circuited_empty {
        BTreeSet::new()
    } else {
        let within = Some(&allowed);
        reached_scopes(
            execution,
            &context,
            plan,
            plan.deny_paths(),
            within,
            &mut state,
        )?
    };
    let mut reachable_scopes = allowed;
    for scope in denied {
        admission::ordered_lookup::<A>(state.admission, reachable_scopes.len(), 1)?;
        reachable_scopes.remove(&scope);
    }
    let dependencies = state.finish()?;
    Ok(RelationalAuthorizationSubjectReach {
        snapshot: plan.snapshot().clone(),
        principal: plan.principal(),
        scope_kind: plan.scope_kind(),
        reachable_scopes,
        short_circuited_empty,
        dependencies,
        counters,
    })
}

/// The scopes any of `paths` reaches, kept only when inside `within`.
fn reached_scopes<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    plan: &RelationalAuthorizationSubjectReachPlan,
    paths: &[RelationalAuthorizationPathPlan],
    within: Option<&BTreeSet<EntityId>>,
    state: &mut State<'_, A>,
) -> ObservationResult<BTreeSet<EntityId>, A> {
    let mut scopes = BTreeSet::new();
    for path in paths {
        let reached = match materialized::scopes(execution, context, plan.principal(), path, state)? {
            Some(scopes) => scopes,
            None => {
                let frontier = reach(execution, context, plan.principal(), path, state)?;
                let mut scopes = BTreeSet::new();
                for witness in &frontier {
                    admission::ordered_insert::<A, EntityId>(state.admission, scopes.len(), 1, 0)?;
                    scopes.insert(witness.current());
                }
                scopes
            }
        };
        for scope in reached {
            admission::prepare(state.admission, 1, 0)?;
            if within.is_none_or(|within| within.contains(&scope)) && !scopes.contains(&scope) {
                admission::ordered_insert::<A, EntityId>(state.admission, scopes.len(), 1, 0)?;
                scopes.insert(scope);
            }
        }
    }
    Ok(scopes)
}
