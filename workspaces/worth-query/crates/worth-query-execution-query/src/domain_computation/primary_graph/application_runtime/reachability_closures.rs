//! Each declared reachability closure's state at the application branch
//! head, for diagnostics: its pairs and, while its graph exceeds the declared
//! `max_depth` or `max_pairs`, the limit it exceeds. An over-budget closure's
//! readers walk the relation live (counted in the work ledger as
//! authorization index fallbacks); raising the declared limit restores it.
use super::retained_storage::WorthQueryRetainedStorageDiagnosticsDenial as Denial;
use super::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::indexes::ReachabilityOverBudget;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryReachabilityClosureState {
    /// The recursive relation that declares the closure, or the ability a
    /// materialization answers (`materialized`).
    pub relation: String,
    /// Whether this is a fully materialized ability rather than a relation's
    /// closure.
    pub materialized: bool,
    /// The closure's declared index name.
    pub index: String,
    /// Pairs the closure holds (none while over budget).
    pub pairs: u64,
    /// The declared limit the relation's graph exceeds, if any.
    pub over_budget: Option<ReachabilityOverBudget>,
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Every declared closure's state at the application branch head, in
    /// relation order.
    pub fn inspect_reachability_closures(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
    ) -> Result<Vec<WorthQueryReachabilityClosureState>, Denial> {
        let execution = phase
            .checked_execution_request_for(&self.runtime.product_runtime)
            .map_err(Denial::Advancement)?;
        let layout = self.runtime.primary_provider.graph_ref().layout_ref();
        let declared: Vec<(String, String, _, bool)> = layout
            .reachability_closures()
            .map(|(relation, index, id)| (relation.to_owned(), index.to_owned(), id, false))
            .chain(
                layout
                    .path_materializations()
                    .map(|(ability, index, id)| (ability.to_owned(), index.to_owned(), id, true)),
            )
            .collect();
        if declared.is_empty() {
            return Ok(Vec::new());
        }
        let states =
            self.runtime
                .primary_provider
                .graph_ref()
                .with_runtime(&execution, |runtime| {
                    let branch = runtime
                        .branch_identity(self.runtime.relational_branch_identity.branch_id())
                        .map_err(|_| Denial::InventoryUnavailable)?;
                    let (_, basis) = runtime
                        .observe_branch(&branch)
                        .map_err(|_| Denial::InventoryUnavailable)?;
                    let snapshot = runtime
                        .snapshots()
                        .snapshot_for_observation(&basis.observation())
                        .map_err(|_| Denial::InventoryUnavailable)?;
                    let states = runtime.reachability_index_states(
                        &snapshot,
                        declared.iter().map(|(_, _, id, _)| *id),
                        &execution,
                    );
                    runtime
                        .snapshots()
                        .release_snapshot(&snapshot)
                        .map_err(|_| Denial::InventoryUnavailable)?;
                    states.map_err(|_| Denial::InventoryUnavailable)
                })?;
        Ok(declared
            .into_iter()
            .filter_map(|(relation, index, id, materialized)| {
                let state = states.iter().find(|state| state.index == id)?;
                Some(WorthQueryReachabilityClosureState {
                    relation,
                    materialized,
                    index,
                    pairs: state.pairs,
                    over_budget: state.over_budget,
                })
            })
            .collect())
    }
}
