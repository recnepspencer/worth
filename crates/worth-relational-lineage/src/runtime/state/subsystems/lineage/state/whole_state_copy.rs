//! Named reconstruction-lane entry point and detached fork for `LineageState`.
//! Every collection is persistent, so [`LineageState::fork_detached`] shares
//! them all and either side copies only what it later writes.

use super::super::recovery_token::{next_state_id, FullLineageRecoveryToken};
use super::LineageState;

impl LineageState {
    /// An independent state for a forked runtime in `O(1)`.
    pub fn fork_detached(&self) -> Self {
        let state_id = next_state_id();
        Self {
            state_id,
            nodes: self.nodes.clone(),
            relation_lineages: self.relation_lineages.clone(),
            relation_lineage_holders: self.relation_lineage_holders.clone(),
            branch_forks: self.branch_forks.clone(),
            fork_children: self.fork_children.clone(),
            name_indexes: self.name_indexes.fork_all(),
            naming_rebuilt_event_frontier: self.naming_rebuilt_event_frontier,
            published_events: self.published_events.clone(),
            published_event_positions: self.published_event_positions.clone(),
            published_group_lineage: self.published_group_lineage.clone(),
            group_states: self.group_states.fork_all(),
            navigation_leads: self.navigation_leads.shared(),
            navigation_cuts: self.navigation_cuts.clone(),
            cold_naming: self.cold_naming.clone(),
            cold_base_moves: self.cold_base_moves,
            branch_generations: self.branch_generations.clone(),
            next_generation: self.next_generation,
            full_history: self
                .full_history
                .as_ref()
                .map(|_| FullLineageRecoveryToken::fresh(state_id)),
            resolution_indexes: self.resolution_indexes.clone(),
            identity_allocator: self.identity_allocator.detached(),
        }
    }

    /// A reconstruction lane's working copy of the lineage state; the lane
    /// token keeps it off every ordinary open, commit and read path.
    pub fn duplicate_for_reconstruction(
        &self,
        _lane: &crate::contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane<'_>,
    ) -> Self {
        self.fork_detached()
    }
}
