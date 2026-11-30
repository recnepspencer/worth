//! A prepared ancestry must survive replacement of the directory backing its cold routes.
use std::sync::{Arc, Weak};

use super::*;
use crate::contracts::lineage::data::events::LineageEventRecord;
use crate::lineage::naming_pages::store::ColdNamingStore;
use crate::lineage::naming_pages::tests::MemSource;
use crate::lineage::tiered::{ColdNamingSource, NamingReadScope, PinnedNamingStore};
use crate::runtime::state::subsystems::lineage::LineageSubsystem;
use worth_relational_storage::internal_port::storage::residency::chunked::cold_member_port::CollectedMembers;

#[derive(Debug)]
pub(super) struct SelectedDirectory(pub(super) Weak<ColdNamingStore>);

impl ColdNamingSource for SelectedDirectory {
    fn store(&self) -> Option<PinnedNamingStore> {
        self.0.upgrade().map(PinnedNamingStore::unpinned)
    }
}

pub(super) fn checkpoint(
    lineage: &LineageSubsystem,
    branches: &[BranchId],
    filed: &mut CollectedMembers,
) -> Arc<ColdNamingStore> {
    let frozen = lineage.freeze_naming();
    let mut sink = CollectedMembers::default();
    let naming = Arc::new(frozen.seal(branches, &mut sink).unwrap());
    filed.members.extend(sink.members);
    let mut available = CollectedMembers::default();
    available.members = filed.members.clone();
    let store = Arc::new(ColdNamingStore::open(
        naming.clone(),
        MemSource::from_sink(available),
    ));
    lineage
        .naming_ack_hook()
        .upgrade()
        .unwrap()
        .try_lock_for_ack()
        .unwrap()
        .consolidate_acknowledged_naming(
            Arc::new(SelectedDirectory(Arc::downgrade(&store))),
            &naming,
            frozen.branch_generations(),
        );
    store
}

pub(super) fn prepared_fork_reads_replacement_checkpoint(
    event: &impl Fn(u64, u64, LineageEventKind, Vec<LineageId>, Vec<LineageId>) -> LineageEventRecord,
    group: &impl Fn(u8, Option<u8>) -> CommittedGroupTransition,
) {
    let lineage = LineageSubsystem::new();
    let main = BranchId("main".into());
    let child = BranchId("cold-child".into());
    let stable = EntityId::new(PartitionId::main(), 1, 1);
    let other = EntityId::new(PartitionId::main(), 2, 1);
    let (l1, l2) = (LineageId(1), LineageId(2));
    let retired = AggregateIdentity::from_bytes([1; 32]);
    {
        let mut state = lineage.state.write();
        state.record_node(assemble_lineage_node(l1, stable));
        state.record_node(assemble_lineage_node(l2, other));
        state
            .install_recovered_event_batch(
                &[event(1, 1, LineageEventKind::Create, vec![], vec![l1])],
                CommitId(1),
            )
            .unwrap();
        state.record_group_lineage(&main, CommitId(1), vec![group(1, None)]);
        state.record_group_lineage(&main, CommitId(2), vec![group(2, Some(1))]);
    }
    let mut filed = CollectedMembers::default();
    let old = checkpoint(&lineage, std::slice::from_ref(&main), &mut filed);
    {
        let mut state = lineage.state.write();
        state
            .install_recovered_event_batch(
                &[event(3, 3, LineageEventKind::Create, vec![], vec![l2])],
                CommitId(3),
            )
            .unwrap();
        state.record_group_lineage(&main, CommitId(3), vec![group(3, Some(2))]);
    }
    let naming = lineage.naming_basis_binding();
    let prepared = naming
        .prepare_fork_ancestry(child.clone(), main.clone(), CommitId(2))
        .unwrap();
    let current = checkpoint(&lineage, std::slice::from_ref(&main), &mut filed);
    drop(old);
    naming.install_prepared_fork_ancestry(prepared);

    let state = lineage.state.read();
    let Some(BranchNameIndex::Current(index)) = state.name_indexes.by_branch.get(&child) else {
        panic!("expected the prepared child's name index");
    };
    let scope = NamingReadScope::new();
    assert_eq!(
        index.live_lineage_in(&PersistentNameHolder::Entity(stable), &scope),
        Some(l1)
    );
    let groups = state
        .group_states
        .by_branch
        .get(&child)
        .unwrap()
        .as_ref()
        .unwrap();
    assert!(groups
        .read(&scope)
        .scheme("test.s")
        .unwrap()
        .is_retired(&retired));
    scope.settle().unwrap();
    drop(current);
}
