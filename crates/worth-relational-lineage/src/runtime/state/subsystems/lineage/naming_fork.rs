//! Prepared cold-safe fork ancestry staging and installation.
//!
//! Historical forks stage their index and group state before durable fork
//! publication, whether the source is cold or still holds full resident history
//! (so a concurrent checkpoint ACK clearing `full_history` mid-fork can never
//! force post-durable cold reads).

use crate::contracts::history::data::coordinates::{BranchId, CommitId};
use crate::lineage::groups::{BranchGroupState, GroupStateDenial};
use crate::lineage::index::PersistentNameBranchIndex;
use crate::lineage::tiered::NamingBaseLink;

use super::name_indexes::BranchNameIndex;
use super::naming_basis::NamingBasisUnavailable;
use super::LineageState;

/// Historical lineage state staged before durable fork publication.
#[derive(Debug)]
pub struct PreparedForkLineage {
    target: BranchId,
    source: BranchId,
    fork_commit_id: CommitId,
    cold_base_moves: u64,
    group_state: Option<BranchGroupState>,
    name_index: Option<PersistentNameBranchIndex>,
}

fn map_group_denial(denial: GroupStateDenial) -> NamingBasisUnavailable {
    match denial {
        GroupStateDenial::StorageUnavailable(cause) => NamingBasisUnavailable::Storage(cause),
        _ => NamingBasisUnavailable::Unrecoverable,
    }
}

impl LineageState {
    /// Prepares a fork from `source` at `fork_commit_id` before durable
    /// publication, staging every historical component (`head/latest > cutoff`)
    /// regardless of `full_history` so cutover performs zero cold reads even if
    /// a concurrent checkpoint ACK clears `full_history` during durable I/O.
    pub(crate) fn prepare_fork_ancestry(
        &self,
        target: BranchId,
        source: BranchId,
        fork_commit_id: CommitId,
    ) -> Result<PreparedForkLineage, NamingBasisUnavailable> {
        if let Some(BranchNameIndex::Current(index)) = self.name_indexes.by_branch.get(&source)
            && index
                .retention_floor()
                .is_some_and(|floor| fork_commit_id < floor)
        {
            return Err(NamingBasisUnavailable::Unrecoverable);
        }
        let mut prepared = PreparedForkLineage {
            target,
            source,
            fork_commit_id,
            cold_base_moves: self.cold_base_moves,
            group_state: None,
            name_index: None,
        };
        if let Some(BranchNameIndex::Current(index)) =
            self.name_indexes.by_branch.get(&prepared.source)
            && index.head().is_some_and(|head| head > fork_commit_id)
        {
            let fork = index
                .fork_at(prepared.target.clone(), fork_commit_id)
                .map_err(|denial| NamingBasisUnavailable::from(&denial))?;
            prepared.name_index = Some(fork);
        }
        if let Some(Ok(groups)) = self.group_states.by_branch.get(&prepared.source)
            && groups.latest_commit().is_some_and(|at| at > fork_commit_id)
        {
            let link = groups
                .base()
                .map(|base| base.forked(prepared.target.clone()));
            let fork = self
                .fork_groups_at(groups, &prepared.source, fork_commit_id, link)
                .map_err(map_group_denial)?;
            prepared.group_state = Some(fork);
        }
        Ok(prepared)
    }

    /// `source`'s `groups` forked over `link` as of `fork_commit`. Only a commit
    /// older than the last checkpoint replays group lineage.
    pub(super) fn fork_groups_at(
        &self,
        groups: &BranchGroupState,
        source: &BranchId,
        fork_commit: CommitId,
        link: Option<NamingBaseLink>,
    ) -> Result<BranchGroupState, GroupStateDenial> {
        if let Some(fork) = groups.fork_at(fork_commit, link.clone())? {
            return Ok(fork);
        }
        let replayed = self.rebuild_historical_group_state(source, fork_commit)?;
        Ok(replayed.rebase_over(groups, link)?)
    }

    /// Installs a fork prepared by [`Self::prepare_fork_ancestry`] after durable
    /// publication, with zero cold reads.
    pub(crate) fn install_prepared_fork_ancestry(&mut self, prepared: PreparedForkLineage) {
        let PreparedForkLineage {
            target,
            source,
            fork_commit_id,
            cold_base_moves,
            group_state,
            name_index,
        } = prepared;
        let base_moved = cold_base_moves != self.cold_base_moves;
        let new_source = self.cold_naming.as_ref().filter(|_| base_moved).cloned();
        let new_root = new_source
            .as_ref()
            .and_then(|_| self.consolidated_fork_root(&source))
            .cloned();
        self.record_fork_ancestry_metadata(target.clone(), source.clone(), fork_commit_id);
        self.bump_branch_generation(&target);
        match group_state {
            Some(mut groups) => {
                // A checkpoint acknowledged since preparation moved the base
                // beneath the undo log the fork inherited.
                if base_moved {
                    if let Some(source) = &new_source {
                        groups.rebind_source(source, new_root.as_ref());
                    }
                    groups.restart_undo_log();
                }
                self.group_states
                    .by_branch
                    .insert(target.clone(), Ok(groups));
            }
            None => self.fork_group_state(&target, &source, fork_commit_id),
        }
        match name_index {
            Some(mut index) => {
                if let Some(source) = &new_source {
                    index.rebind_source(source, new_root.as_ref());
                }
                self.name_indexes
                    .by_branch
                    .insert(target.clone(), BranchNameIndex::Current(index));
            }
            None => self.fork_name_index(&target, &source, fork_commit_id),
        }
    }

    /// ACK has already resolved the source branch's route in the new directory.
    fn consolidated_fork_root(&self, source: &BranchId) -> Option<&BranchId> {
        let index_base = match self.name_indexes.by_branch.get(source) {
            Some(BranchNameIndex::Current(index)) => index.base(),
            _ => None,
        };
        index_base
            .or_else(|| {
                self.group_states
                    .by_branch
                    .get(source)?
                    .as_ref()
                    .ok()?
                    .base()
            })
            .map(NamingBaseLink::checkpointed_root)
    }

    /// Registers `target` forked from `source` at `fork_commit_id`.
    pub(crate) fn register_fork_ancestry(
        &mut self,
        target: BranchId,
        source: BranchId,
        fork_commit_id: CommitId,
    ) {
        self.install_prepared_fork_ancestry(PreparedForkLineage {
            target,
            source,
            fork_commit_id,
            cold_base_moves: self.cold_base_moves,
            group_state: None,
            name_index: None,
        });
    }
}

#[cfg(test)]
mod tests {
    mod checkpoint_routes;

    use std::collections::BTreeSet;

    use super::*;
    use crate::contracts::aggregate_identity::group_lineage::AggregateGroupLineageEvent as GEv;
    use crate::contracts::aggregate_identity::transition::group::delta::{
        AggregateGroupAssignment, AggregateGroupChange,
    };
    use crate::contracts::aggregate_identity::transition::group::model::{
        AggregateContinuityRule, AggregateGroupMembers, AggregateGroupScheme,
        AggregateGroupSchemeId, AggregateMemberRole,
    };
    use crate::contracts::aggregate_identity::transition::group::transition_result::AggregateGroupTransition;
    use crate::contracts::graph_member::NativeMemberKey;
    use crate::contracts::identity::data::primitives::{LineageId, PartitionId};
    use crate::contracts::identity::data::record_ids::EntityId;
    use crate::contracts::lineage::data::events::LineageEventKind;
    use crate::contracts::lineage::data::graph::assemble_lineage_node;
    use crate::contracts::lineage::data::naming::{
        PersistentNameHolder, PersistentNameIdentity, PersistentNameIdentityOwnerPort as _,
    };
    use crate::lineage::groups::{CommittedGroupTransition, GroupTransitionKind};
    use crate::lineage::naming_pages::tests::unnamed_retirement_and_group_log_carry::unnamed_event;
    use worth_foundational::facade::AggregateIdentity;

    #[test]
    fn historical_fork_preserves_ancestry_through_retention_and_checkpoint_ack() {
        let mut state = LineageState::empty();
        let (main, child) = (BranchId("main".into()), BranchId("hist-child".into()));
        let entity = |id| EntityId::new(PartitionId::main(), id, 1);
        let (l1, l2) = (LineageId(1), LineageId(2));
        for lineage in [l1, l2] {
            state.record_node(assemble_lineage_node(lineage, entity(lineage.0)));
        }
        let scheme = AggregateGroupScheme::new(
            AggregateGroupSchemeId::new("test.s").unwrap(),
            AggregateContinuityRule::Anchor,
        );
        let mk_grp = |g: u8, retired: Option<u8>| {
            let gid = AggregateIdentity::from_bytes([g; 32]);
            let name = PersistentNameIdentity::from_minted_digest([g; 32]);
            let mut members = AggregateGroupMembers::new();
            members
                .insert(
                    name,
                    NativeMemberKey::Entity(entity(u64::from(g))),
                    AggregateMemberRole::Anchor,
                )
                .unwrap();
            let assign = AggregateGroupAssignment {
                identity: gid,
                anchor: name.into(),
                sources: Vec::new(),
                change: AggregateGroupChange::Born(members),
            };
            let retired: BTreeSet<_> = retired
                .map(|r| AggregateIdentity::from_bytes([r; 32]))
                .into_iter()
                .collect();
            let lineage = retired
                .iter()
                .map(|&group| GEv::Retired { group })
                .chain([GEv::Born { group: gid }])
                .collect();
            CommittedGroupTransition {
                kind: GroupTransitionKind::Partition,
                scheme: scheme.clone(),
                transition: AggregateGroupTransition {
                    assignments: vec![assign],
                    retired,
                    lineage,
                },
            }
        };
        for (c, kind, src, tgt, g, ret) in [
            (1, LineageEventKind::Create, vec![], vec![l1], 1, None),
            (2, LineageEventKind::Create, vec![], vec![l2], 2, Some(1)),
            (3, LineageEventKind::Retire, vec![l1], vec![], 3, Some(2)),
        ] {
            let batch = [unnamed_event(c, &main, CommitId(c), kind, src, tgt)];
            state
                .install_recovered_event_batch(&batch, CommitId(c))
                .unwrap();
            state.record_group_lineage(&main, CommitId(c), vec![mk_grp(g, ret)]);
        }
        if let Some(BranchNameIndex::Current(src)) = state.name_indexes.by_branch.get_mut(&main) {
            src.advance_retention_floor(CommitId(2)).unwrap();
        }
        assert!(state.full_history.is_some());
        let prepared = state
            .prepare_fork_ancestry(child.clone(), main.clone(), CommitId(2))
            .unwrap();
        assert!(prepared.name_index.is_some() && prepared.group_state.is_some());
        state.full_history = None;
        state.published_group_lineage.clear();
        state.install_prepared_fork_ancestry(prepared);
        let basis = state.authoritative_branch_naming_basis(&child);
        assert_eq!(
            basis
                .live_lineages
                .get(&PersistentNameHolder::Entity(entity(1))),
            Some(&l1)
        );
        let Some(BranchNameIndex::Current(idx)) = state.name_indexes.by_branch.get(&child) else {
            panic!("expected current child index");
        };
        assert_eq!(
            (idx.head(), idx.retention_floor()),
            (Some(CommitId(2)), Some(CommitId(2)))
        );
        let g1_key = crate::contracts::lineage::data::name_resolution::PersistentNameKey::Group(
            AggregateIdentity::from_bytes([1; 32]),
        );
        assert!(idx
            .resolve(
                g1_key,
                CommitId(1),
                &crate::contracts::lineage::data::name_resolution::PersistentNameSelection::Exact,
            )
            .result
            .is_err());
        state.record_group_lineage(&child, CommitId(4), vec![mk_grp(4, Some(2))]);
        let groups = state
            .group_states
            .by_branch
            .get_mut(&child)
            .unwrap()
            .as_mut()
            .unwrap();
        groups.forget_undo_before(CommitId(3));
        let fork = groups.fork_at(CommitId(3), None).unwrap().unwrap();
        assert_eq!(fork.latest_commit(), Some(CommitId(2)));
        assert!(fork.earliest_commit().unwrap() <= fork.latest_commit().unwrap());
        let at = state.group_state_at(&child, CommitId(3)).unwrap();
        assert_eq!(at.latest_commit(), Some(CommitId(2)));
        assert!(at.earliest_commit().unwrap() <= at.latest_commit().unwrap());
        checkpoint_routes::prepared_fork_reads_replacement_checkpoint(&mk_grp);
    }
}
