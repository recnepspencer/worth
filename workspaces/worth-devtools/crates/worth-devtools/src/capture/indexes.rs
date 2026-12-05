//! Managed indexes as declared, with update counts from the waterfall, each
//! reachability closure's size, ceiling and readers, and the Home's Signal
//! and Bridge diagnostics. Counts and diagnostics describe the whole Home,
//! so only a whole-product reader sees them.
use worth_query_host::facade::diagnostics::{
    GraphLawSummary, IndexDescriptor, ReachabilityOverBudget, SchemaCatalog,
    WorthQueryReachabilityClosureState,
};
use worth_query_host::{Home, InstallableProgram};

use super::transactions::Waterfall;

#[derive(Clone, Debug)]
pub struct IndexRow {
    pub index: IndexDescriptor,
    /// Updates the kept transactions counted; none when withheld.
    pub updates: Option<u64>,
}

/// One maintained reachability closure at the serving head.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClosureRow {
    /// The recursive relation, or the materialized ability.
    pub relation: String,
    pub index: String,
    pub materialized: bool,
    /// Pairs the closure holds; none while over budget.
    pub pairs: u64,
    /// The relation's declared ceiling; none for a materialized ability.
    pub max_depth: Option<u32>,
    pub max_pairs: Option<u64>,
    /// The ceiling the graph exceeds: readers then walk the relation live.
    pub over_budget: Option<ReachabilityOverBudget>,
    /// Abilities whose compiled plan reads this closure.
    pub abilities: Vec<String>,
}

impl ClosureRow {
    /// The budget column: within its ceiling, or which ceiling it exceeds.
    pub fn budget_text(&self) -> String {
        match self.over_budget {
            None => "within".into(),
            Some(ReachabilityOverBudget::Depth { maximum_depth }) => {
                format!("over depth {maximum_depth} → live walk")
            }
            Some(ReachabilityOverBudget::Pairs { maximum_pairs }) => {
                format!("over {maximum_pairs} pairs → live walk")
            }
        }
    }
}

/// Structured snapshot of `SignalRuntimeDiagnosticsSummary` for dark metric cards.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignalDiagnosticsView {
    pub profile: String,
    pub parallel_admission: String,
    pub active_nodes: u32,
    pub clean_nodes: u32,
    pub stale_nodes: u32,
    pub dirty_nodes: u32,
    pub dependency_edges: u32,
    pub subscriber_edges: u32,
    pub arena_capacity: u32,
    pub tombstones: u32,
    pub partition_interner: u32,
    pub eval_calls: u64,
    pub nodes_evaluated: u64,
    pub nodes_recomputed: u64,
    pub memo_hits: u64,
    pub memo_misses: u64,
    pub inv_nodes_visited: u64,
    pub txn_commits: u64,
    pub txn_rollbacks: u64,
    pub plans_built: u64,
    pub stages_executed: u64,
    pub checkpoint_flushes: u64,
}

#[derive(Clone, Debug, Default)]
pub struct IndexesView {
    pub rows: Vec<IndexRow>,
    /// Every declared closure; none when withheld, an error when refused.
    pub closures: Option<Result<Vec<ClosureRow>, String>>,
    /// Home-wide counts and diagnostics were withheld from this session.
    pub withheld: bool,
    pub signal: Option<Result<SignalDiagnosticsView, String>>,
    pub bridge_action: Option<String>,
    pub bridge_route: Option<String>,
    pub bridge_evaluation: Option<String>,
}

pub(crate) fn capture<P: InstallableProgram>(
    home: &Home<P>,
    schema: &SchemaCatalog,
    waterfall: &Waterfall,
    whole_product: bool,
) -> IndexesView {
    let updates = whole_product.then(|| waterfall.index_updates());
    let rows = schema
        .managed_indexes
        .iter()
        .map(|index| IndexRow {
            index: index.clone(),
            updates: updates
                .as_ref()
                .map(|counts| counts.get(&index.name).copied().unwrap_or(0)),
        })
        .collect();
    if !whole_product {
        return IndexesView { rows, withheld: true, ..IndexesView::default() };
    }
    IndexesView {
        rows,
        withheld: false,
        closures: Some(capture_closures(home, schema)),
        signal: Some(capture_signal(home)),
        bridge_action: home.explain_last_bridge_action().map(|e| format!("{e:#?}")),
        bridge_route: home.explain_last_bridge_route().map(|e| format!("{e:#?}")),
        bridge_evaluation: home.explain_last_bridge_evaluation().map(|e| format!("{e:#?}")),
    }
}

fn capture_closures<P: InstallableProgram>(
    home: &Home<P>,
    schema: &SchemaCatalog,
) -> Result<Vec<ClosureRow>, String> {
    let states = home.diagnostics().reachability_closures().map_err(|denial| format!("{denial:?}"))?;
    Ok(closure_rows(&states, schema))
}

/// Joins each closure's state with its relation's declared ceiling and the
/// abilities whose plan reads it, by step (`closure:<index>`) or as their
/// materialization.
pub fn closure_rows(states: &[WorthQueryReachabilityClosureState], schema: &SchemaCatalog) -> Vec<ClosureRow> {
    states
        .iter()
        .map(|state| {
            let ceiling = schema
                .relations
                .iter()
                .filter(|relation| relation.name == state.relation)
                .flat_map(|relation| &relation.graph_laws)
                .find_map(|law| match law {
                    GraphLawSummary::ReachabilityClosure { index, max_depth, max_pairs }
                        if *index == state.index =>
                    {
                        Some((*max_depth, *max_pairs))
                    }
                    _ => None,
                });
            let step = format!("closure:{}", state.index);
            let mut abilities: Vec<String> = schema
                .authorization
                .ability_policies
                .iter()
                .filter(|policy| {
                    policy.materialization.as_deref() == Some(state.index.as_str())
                        || policy.step_plans.iter().flatten().any(|planned| *planned == step)
                })
                .map(|policy| policy.ability.clone())
                .collect();
            abilities.dedup();
            ClosureRow {
                relation: state.relation.clone(),
                index: state.index.clone(),
                materialized: state.materialized,
                pairs: state.pairs,
                max_depth: ceiling.map(|(depth, _)| depth),
                max_pairs: ceiling.map(|(_, pairs)| pairs),
                over_budget: state.over_budget,
                abilities,
            }
        })
        .collect()
}

fn capture_signal<P: InstallableProgram>(home: &Home<P>) -> Result<SignalDiagnosticsView, String> {
    let summary = home
        .materialize_signal_runtime_diagnostics()
        .map_err(|denial| format!("{denial:?}"))?;
    let g = &summary.graph;
    let m = &summary.metrics;
    let p = &summary.parallel_admission;
    let parallel_admission = format!(
        "min tasks {}/{}/{}/{}",
        p.throughput_min_parallel_tasks,
        p.balanced_min_parallel_tasks,
        p.latency_bounded_min_parallel_tasks,
        p.full_parallel_min_tasks,
    );
    Ok(SignalDiagnosticsView {
        profile: format!("{:?}", g.profile),
        parallel_admission,
        active_nodes: g.active_node_count,
        clean_nodes: g.clean_node_count,
        stale_nodes: g.maybe_stale_node_count,
        dirty_nodes: g.dirty_node_count,
        dependency_edges: g.dependency_edge_count,
        subscriber_edges: g.subscriber_edge_count,
        arena_capacity: g.arena_capacity,
        tombstones: g.tombstone_count,
        partition_interner: g.partition_interner_size,
        eval_calls: m.evaluation.evaluation_calls,
        nodes_evaluated: m.evaluation.nodes_evaluated,
        nodes_recomputed: m.evaluation.nodes_recomputed,
        memo_hits: m.evaluation.memoization_hits,
        memo_misses: m.evaluation.memoization_misses,
        inv_nodes_visited: m.invalidation.invalidation_nodes_visited,
        txn_commits: m.transaction.transaction_commit_count,
        txn_rollbacks: m.transaction.transaction_rollback_count,
        plans_built: m.planner.plans_built,
        stages_executed: m.execution.stage_execution_count,
        checkpoint_flushes: m.checkpoint.checkpoint_flushes,
    })
}
