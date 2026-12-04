//! Checkpoint naming installation. Reopen installs resident headers and cold
//! routes, then drops full-history rebuild authority.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_relational_storage::internal_port::storage::substrate::owned_state::RuntimeOwnedState;

use crate::contracts::aggregate_identity::transition::group::model::AggregateContinuityRule;
use crate::contracts::history::data::coordinates::{BranchId, CommitId};
use crate::lineage::groups::{BranchGroupState, GroupStateDenial};
use crate::lineage::index::{PersistentNameBranchIndex, PersistentNameIndexDenial};
use crate::lineage::naming_pages::CheckpointNamingState;
use crate::lineage::tiered::{ColdNamingSource, HiddenCommits, NamingBaseLink};

use super::name_indexes::BranchNameIndex;
use super::{LineageState, LineageSubsystem};

/// Frozen mutation stamps and the hidden group ranges sealed for each branch.
pub type CapturedNamingBranches = BTreeMap<BranchId, (u64, Option<Arc<HiddenCommits>>)>;

/// The weakly referenced owner of checkpoint naming consolidation.
#[derive(Debug)]
pub struct LineageNamingAckHook {
    state: RuntimeOwnedState<LineageState>,
}

/// Serializes directory swap and naming consolidation with naming readers.
pub struct LineageNamingAckGuard<'a>(std::sync::RwLockWriteGuard<'a, LineageState>);

impl LineageNamingAckGuard<'_> {
    pub fn consolidate_acknowledged_naming(
        mut self,
        source: Arc<dyn ColdNamingSource>,
        naming: &CheckpointNamingState,
        captured_branches: &CapturedNamingBranches,
    ) {
        consolidate_locked(&mut self.0, source, naming, captured_branches);
    }
}

impl LineageNamingAckHook {
    pub(super) fn new(state: RuntimeOwnedState<LineageState>) -> Self {
        Self { state }
    }

    /// Returns `None` rather than deadlocking with reads that need selection.
    pub fn try_lock_for_ack(&self) -> Option<LineageNamingAckGuard<'_>> {
        self.state.try_write().map(LineageNamingAckGuard)
    }
}

fn consolidate_locked(
    state: &mut LineageState,
    source: Arc<dyn ColdNamingSource>,
    naming: &CheckpointNamingState,
    captured_branches: &CapturedNamingBranches,
) {
    state.cold_naming = Some(source.clone());
    state.cold_base_moves += 1;
    let mut cleaned = BTreeSet::new();
    for root in &naming.branches {
        let captured = captured_branches
            .get(&root.branch)
            .map_or(0, |(generation, _)| *generation);
        if state
            .branch_generations
            .get(&root.branch)
            .copied()
            .unwrap_or(0)
            != captured
        {
            continue;
        }
        let link = NamingBaseLink::new(source.clone(), root.branch.clone());
        if let Some(lead) = state.navigation_leads.get_mut(&root.branch) {
            // The root holds the lead the capture froze; the branch is cut
            // from it again.
            if let Some(BranchNameIndex::Current(index)) = &mut lead.index {
                index.rebind_clean(link.clone());
                if let Some(header) = root.index {
                    index.adopt_checkpointed_span(
                        header.earliest_commit.map(CommitId),
                        header.head.map(CommitId),
                    );
                }
            }
            if let Some(Ok(groups)) = &mut lead.groups {
                groups.rebind_clean(link);
            }
            state.recut_navigated(&root.branch);
            cleaned.insert(root.branch.clone());
            continue;
        }
        if let Some(BranchNameIndex::Current(index)) =
            state.name_indexes.by_branch.get_mut(&root.branch)
        {
            index.rebind_clean(link.clone());
            if let Some(header) = root.index {
                index.adopt_checkpointed_span(
                    header.earliest_commit.map(CommitId),
                    header.head.map(CommitId),
                );
            }
        }
        if let Some(Ok(groups)) = state.group_states.by_branch.get_mut(&root.branch) {
            groups.rebind_clean(link);
        }
        cleaned.insert(root.branch.clone());
    }
    // Route dirty branches to the nearest ancestor in the sealed roster.
    let remaining: BTreeSet<_> = state
        .name_indexes
        .by_branch
        .keys()
        .chain(state.group_states.by_branch.keys())
        .chain(state.navigation_leads.keys())
        .filter(|b| !cleaned.contains(*b))
        .cloned()
        .collect();
    for branch in remaining {
        use std::ops::ControlFlow::{Break, Continue};
        let Ok(nearest) = worth_relational_branch::internal_port::history::access::ancestry_walk::walk_acyclic_chain(
            branch.clone(),
            &mut BTreeSet::new(),
            || Ok::<_, std::convert::Infallible>(()),
            |cursor| {
                Ok(if let Some(root) = naming.root(&cursor) {
                    Break(Some(root))
                } else if let Some((parent, _)) = state.fork_ancestry.parents().get(&cursor) {
                    Continue(parent.clone())
                } else {
                    Break(None)
                })
            },
        );
        let Some(root) = nearest.flatten() else {
            continue;
        };
        let anc = &root.branch;
        if let Some(BranchNameIndex::Current(index)) = state.name_indexes.by_branch.get_mut(&branch)
        {
            index.rebind_source(&source, Some(anc));
        }
        let mask = captured_branches
            .get(anc)
            .and_then(|(_, mask)| mask.as_ref());
        let paged = root
            .groups
            .as_ref()
            .and_then(|header| header.latest_commit)
            .map(CommitId);
        let route_groups = |groups: &mut BranchGroupState| {
            groups.rebind_source(&source, Some(anc));
            if let Some(mask) = mask {
                groups.adopt_settlement(mask, paged);
            }
        };
        if let Some(Ok(groups)) = state.group_states.by_branch.get_mut(&branch) {
            route_groups(groups);
        }
        if let Some(lead) = state.navigation_leads.get_mut(&branch) {
            if let Some(BranchNameIndex::Current(index)) = &mut lead.index {
                index.rebind_source(&source, Some(anc));
            }
            if let Some(Ok(groups)) = &mut lead.groups {
                route_groups(groups);
            }
        }
    }
    if let Some(through) = naming.group_log_through {
        // Retire the frames covered by the selected checkpoint.
        state.full_history = None;
        state
            .published_group_lineage
            .retain(|record| record.commit.0 > through);
    }
}

pub(super) fn rule_of(tag: u8) -> Option<AggregateContinuityRule> {
    match tag {
        1 => Some(AggregateContinuityRule::Anchor),
        2 => Some(AggregateContinuityRule::Boundary),
        3 => Some(AggregateContinuityRule::ProducerRole),
        _ => None,
    }
}

impl LineageSubsystem {
    pub fn new() -> Self {
        let state = RuntimeOwnedState::new(LineageState::empty());
        let ack_hook = Arc::new(LineageNamingAckHook::new(state.share()));
        Self {
            discovery_metadata: Default::default(),
            state,
            ack_hook,
            node_residency: Default::default(),
            event_residency: Default::default(),
            event_admissions: Default::default(),
        }
    }

    pub fn fork(&self) -> Self {
        self.fork_with_pinned_cold().0
    }

    /// Installs cold routes and headers in O(branches + schemes), without I/O.
    pub fn install_cold_naming(
        &self,
        source: Arc<dyn ColdNamingSource>,
        naming: &CheckpointNamingState,
    ) {
        let mut state = self.state.write();
        state.full_history = None;
        state.naming_rebuilt_event_frontier = Some(u64::MAX);
        state.published_group_lineage.clear();
        state.name_indexes.clear();
        state.group_states.by_branch.clear();
        state.navigation_leads.clear();
        state.navigation_cuts = crate::lineage::tiered::CowMap::new();
        for root in &naming.branches {
            let branch: BranchId = root.branch.clone();
            let link = NamingBaseLink::new(source.clone(), branch.clone());
            if let Some(header) = root.index {
                let index = if header.unavailable {
                    BranchNameIndex::Unavailable(PersistentNameIndexDenial::CheckpointedUnavailable)
                } else {
                    BranchNameIndex::Current(PersistentNameBranchIndex::over(
                        branch.clone(),
                        header.retention_floor.map(CommitId),
                        header.earliest_commit.map(CommitId),
                        header.head.map(CommitId),
                        Some(link.clone()),
                    ))
                };
                state.name_indexes.by_branch.insert(branch.clone(), index);
            }
            if let Some(header) = &root.groups {
                let groups = if header.unavailable {
                    Err(GroupStateDenial::CheckpointedUnavailable)
                } else {
                    let schemes = header.schemes.iter().filter_map(|scheme| {
                        let rule = rule_of(scheme.rule)?;
                        Some((scheme.id.clone(), rule, CommitId(scheme.born)))
                    });
                    Ok(BranchGroupState::over(
                        schemes,
                        header.earliest_commit.map(CommitId),
                        header.latest_commit.map(CommitId),
                        Some(link.clone()),
                    ))
                };
                state.group_states.by_branch.insert(branch, groups);
            }
        }
        // The manifest validates these origins against the live branch cells.
        for edge in &naming.retired_forks {
            state.record_fork_ancestry_metadata(
                edge.branch.clone(),
                edge.parent.clone(),
                CommitId(edge.fork_commit),
            );
        }
        state.cold_naming = Some(source);
        state.cold_base_moves += 1;
    }

    /// Forks the routes and pins their exact directory under the same lock.
    pub fn fork_with_pinned_cold(
        &self,
    ) -> (Self, Option<crate::lineage::tiered::PinnedNamingStore>) {
        let admissions = self.event_admissions.read();
        let (detached_state, pinned) = {
            let state = self.state.read();
            let pinned = state.cold_naming.as_ref().and_then(|source| source.store());
            (state.fork_detached(), pinned)
        };
        let state = RuntimeOwnedState::new(detached_state);
        let ack_hook = Arc::new(LineageNamingAckHook::new(state.share()));
        let forked = Self {
            discovery_metadata: Default::default(),
            state,
            ack_hook,
            node_residency: self.node_residency.detached(),
            event_residency: self.event_residency.detached(),
            event_admissions: RuntimeOwnedState::new(admissions.clone()),
        };
        (forked, pinned)
    }

    pub fn has_cold_naming(&self) -> bool {
        self.state.read().cold_naming.is_some()
    }

    /// Compacts the name index in O(branch rows). Group history is retained.
    pub fn advance_naming_retention_floor(
        &self,
        branch: &BranchId,
        floor: CommitId,
    ) -> Result<(), PersistentNameIndexDenial> {
        let mut state = self.state.write();
        if let Some(BranchNameIndex::Current(index)) = state.name_indexes.by_branch.get_mut(branch)
        {
            index.advance_retention_floor(floor)?;
            state.bump_branch_generation(branch);
        }
        Ok(())
    }
}
