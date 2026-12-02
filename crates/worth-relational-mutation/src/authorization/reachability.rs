//! Single-pass subject reachability with shared memoization, two-mode
//! evaluation (`AcyclicMemoized` vs `FixedPointTabulated`), and dead-branch
//! outsider short-circuiting.
use std::collections::BTreeSet;

use crate::contracts::identity::data::primitives::KindId;
use crate::contracts::identity::data::record_ids::EntityId;
use worth_relational_branch::internal_port::snapshots::data::SnapshotHandle;
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::view::VisibilityProjectionView;
use worth_relational_contracts::internal_port::schema::data::aspect_contracts::lowered_plan::AspectContractPlanCatalog;

use super::admission::{self, ObservationResult};
use super::evidence::RelationalAuthorizationPathDependencies;
use super::path_evaluation::admitted::state::{Context, State, Witness};
use super::plan_validation::validate_path_for_kinds;
use super::{
    RelationalAuthorizationBudgetedObservationStop as Stop,
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationObservationCounters,
    RelationalAuthorizationObservationDenial, RelationalAuthorizationPathPlan,
    RelationalAuthorizationPlanDenial, RelationalAuthorizationTraversalMode,
};

mod constraints;
mod memo;
use memo::ReachabilityMemo;

/// Evaluator strategy selected structurally from the installed policy paths.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RelationalAuthorizationEvaluationMode {
    /// Policy contains no recursive/transitive steps; evaluated by memoized
    /// acyclic traversal.
    AcyclicMemoized,
    /// Policy contains bounded transitive steps; evaluated via cycle-safe
    /// monotone least fixed-point tabulation.
    FixedPointTabulated,
}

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
    evaluation_mode: RelationalAuthorizationEvaluationMode,
}

impl RelationalAuthorizationSubjectReachPlan {
    pub fn try_new(
        snapshot: SnapshotHandle,
        principal: EntityId,
        principal_kind: KindId,
        scope_kind: KindId,
        allow_paths: impl IntoIterator<Item = RelationalAuthorizationPathPlan>,
        deny_paths: impl IntoIterator<Item = RelationalAuthorizationPathPlan>,
    ) -> Result<Self, RelationalAuthorizationPlanDenial> {
        let allow_paths: Vec<_> = allow_paths.into_iter().collect();
        let deny_paths: Vec<_> = deny_paths.into_iter().collect();
        if allow_paths.is_empty() {
            return Err(RelationalAuthorizationPlanDenial::NoPaths);
        }
        for (index, path) in allow_paths.iter().enumerate() {
            validate_path_for_kinds(principal_kind, scope_kind, index, path)?;
        }
        for (offset, path) in deny_paths.iter().enumerate() {
            validate_path_for_kinds(principal_kind, scope_kind, allow_paths.len() + offset, path)?;
        }
        let has_transitive = allow_paths
            .iter()
            .chain(&deny_paths)
            .flat_map(|path| path.traversals())
            .any(|step| {
                matches!(
                    step.mode(),
                    RelationalAuthorizationTraversalMode::Transitive { .. }
                )
            });
        let evaluation_mode = if has_transitive {
            RelationalAuthorizationEvaluationMode::FixedPointTabulated
        } else {
            RelationalAuthorizationEvaluationMode::AcyclicMemoized
        };
        Ok(Self {
            snapshot,
            principal,
            principal_kind,
            scope_kind,
            allow_paths,
            deny_paths,
            evaluation_mode,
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

    pub const fn evaluation_mode(&self) -> RelationalAuthorizationEvaluationMode {
        self.evaluation_mode
    }
}

/// Complete, snapshot-pinned subject reachability result for one principal and
/// one policy, reusable across batch `check_many` and branch-pruned
/// `lookup_resources` calls.
#[derive(Debug)]
pub struct RelationalAuthorizationSubjectReach {
    snapshot: SnapshotHandle,
    principal: EntityId,
    scope_kind: KindId,
    evaluation_mode: RelationalAuthorizationEvaluationMode,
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

    pub const fn evaluation_mode(&self) -> RelationalAuthorizationEvaluationMode {
        self.evaluation_mode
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

/// Computes all allowed scopes reachable from `plan.principal()` in a single
/// pass using a shared memo table across all allow and deny paths.
///
/// Complexity: O(|paths| * (V_reached + E_reached) log V_reached) with every
/// `(entity, relation, direction)` adjacency list and `(entity, field)` read
/// fetched from storage at most once across the entire policy.
pub fn evaluate_subject_reach<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    aspect_plans: &AspectContractPlanCatalog,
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
    let context = Context { aspect_plans, view };
    let mut counters = RelationalAuthorizationObservationCounters {
        entity_records_inspected: 1,
        ..Default::default()
    };
    let mut state = State::new(plan.principal(), &mut counters, admission)?;
    let mut memo = ReachabilityMemo::default();

    let mut allowed = BTreeSet::new();
    for path in plan.allow_paths() {
        let reached = eval_path_scopes(execution, &context, plan.principal(), path, &mut memo, &mut state)?;
        for scope in reached {
            if !allowed.contains(&scope) {
                admission::ordered_insert::<A, EntityId>(state.admission, allowed.len(), 1, 0)?;
                allowed.insert(scope);
            }
        }
    }

    // Dead-branch short-circuit: an outsider with zero allowed scopes cannot
    // be made allowed by any deny path, so skip deny evaluation completely.
    if allowed.is_empty() {
        let dependencies = state.finish()?;
        return Ok(RelationalAuthorizationSubjectReach {
            snapshot: plan.snapshot().clone(),
            principal: plan.principal(),
            scope_kind: plan.scope_kind(),
            evaluation_mode: plan.evaluation_mode(),
            reachable_scopes: BTreeSet::new(),
            short_circuited_empty: true,
            dependencies,
            counters,
        });
    }

    let mut denied = BTreeSet::new();
    for path in plan.deny_paths() {
        let reached = eval_path_scopes(execution, &context, plan.principal(), path, &mut memo, &mut state)?;
        for scope in reached {
            if allowed.contains(&scope) && !denied.contains(&scope) {
                admission::ordered_insert::<A, EntityId>(state.admission, denied.len(), 1, 0)?;
                denied.insert(scope);
            }
        }
    }

    let reachable_scopes = allowed.difference(&denied).copied().collect();
    let dependencies = state.finish()?;
    Ok(RelationalAuthorizationSubjectReach {
        snapshot: plan.snapshot().clone(),
        principal: plan.principal(),
        scope_kind: plan.scope_kind(),
        evaluation_mode: plan.evaluation_mode(),
        reachable_scopes,
        short_circuited_empty: false,
        dependencies,
        counters,
    })
}

fn eval_path_scopes<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    principal: EntityId,
    path: &RelationalAuthorizationPathPlan,
    memo: &mut ReachabilityMemo,
    state: &mut State<'_, A>,
) -> ObservationResult<BTreeSet<EntityId>, A> {
    admission::ordered_insert::<A, Witness>(state.admission, 0, 1, std::mem::size_of::<EntityId>())?;
    let mut frontier = BTreeSet::from([Witness {
        entities: vec![principal],
    }]);
    state.counters.paths_evaluated += 1;
    state.counters.maximum_frontier_width =
        state.counters.maximum_frontier_width.max(frontier.len());
    memo.apply_constraints(execution, context, path, 0, &mut frontier, state)?;
    for (index, traversal) in path.traversals().iter().enumerate() {
        if frontier.is_empty() {
            break;
        }
        frontier = memo.step(execution, context, traversal, &frontier, state)?;
        memo.apply_constraints(execution, context, path, index + 1, &mut frontier, state)?;
        state.counters.maximum_frontier_width =
            state.counters.maximum_frontier_width.max(frontier.len());
    }
    let mut scopes = BTreeSet::new();
    for witness in frontier {
        let entity = witness.current();
        if !scopes.contains(&entity) {
            admission::ordered_insert::<A, EntityId>(state.admission, scopes.len(), 1, 0)?;
            scopes.insert(entity);
        }
    }
    Ok(scopes)
}
