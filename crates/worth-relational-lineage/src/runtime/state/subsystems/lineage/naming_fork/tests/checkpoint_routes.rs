//! A prepared ancestry must survive replacement of the directory backing its cold routes.
use std::sync::{Arc, Weak};

use super::*;
use crate::lineage::naming_pages::store::ColdNamingStore;
use crate::lineage::naming_pages::tests::MemSource;
use crate::lineage::tiered::{ColdNamingSource, NamingReadScope, PinnedNamingStore};
use crate::runtime::state::subsystems::lineage::LineageSubsystem;
use worth_relational_storage::internal_port::storage::residency::chunked::cold_member_port::CollectedMembers;

#[derive(Debug)]
struct SelectedDirectory(Weak<ColdNamingStore>);

impl ColdNamingSource for SelectedDirectory {
    fn store(&self) -> Option<PinnedNamingStore> {
        self.0.upgrade().map(PinnedNamingStore::unpinned)
    }
}

fn checkpoint(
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
    group: &impl Fn(u8, Option<u8>) -> CommittedGroupTransition,
) {
    let lineage = LineageSubsystem::new();
    let naming = lineage.naming_basis_binding();
    let main = BranchId("main".into());
    let feature = BranchId("feature".into());
    let child = BranchId("cold-child".into());
    let entity = |id| EntityId::new(PartitionId::main(), id, 1);
    let publish = |branch: &BranchId, commit, id, retired| {
        let mut state = lineage.state.write();
        let lineage = LineageId(u64::from(id));
        state.record_node(assemble_lineage_node(lineage, entity(u64::from(id))));
        let at = CommitId(commit);
        let event =
            |id, kind, sources, targets| unnamed_event(id, branch, at, kind, sources, targets);
        let mut events = vec![event(
            commit * 2,
            LineageEventKind::Create,
            vec![],
            vec![lineage],
        )];
        if let Some(retired) = retired {
            let retired = LineageId(u64::from(retired));
            events.push(event(
                commit * 2 + 1,
                LineageEventKind::Retire,
                vec![retired],
                vec![],
            ));
        }
        state.install_recovered_event_batch(&events, at).unwrap();
        state.record_group_lineage(branch, at, vec![group(id, retired)]);
    };
    publish(&main, 1, 1, None);
    let mut filed = CollectedMembers::default();
    let old = checkpoint(&lineage, std::slice::from_ref(&main), &mut filed);
    naming.register_fork_ancestry(feature.clone(), main.clone(), CommitId(1));
    publish(&main, 2, 3, Some(1));
    publish(&feature, 3, 2, None);
    publish(&feature, 4, 4, Some(2));

    let prepared = naming
        .prepare_fork_ancestry(child.clone(), feature.clone(), CommitId(3))
        .unwrap();
    let current = checkpoint(&lineage, &[main.clone(), feature.clone()], &mut filed);
    assert!(current.state().root(&feature).is_some());
    drop(old);
    naming.install_prepared_fork_ancestry(prepared);
    let expected = [
        (&child, [true, true, false, false]),
        (&main, [false, false, true, false]),
    ];
    assert_shows(&lineage, &expected);

    // A reopened directory forks behind the same checkpoint from its pages.
    let reopened = LineageSubsystem::new();
    let selected = Arc::new(SelectedDirectory(Arc::downgrade(&current)));
    reopened.install_cold_naming(selected, current.state());
    reopened
        .naming_basis_binding()
        .register_fork_ancestry(child.clone(), feature, CommitId(3));
    assert_shows(&reopened, &expected);
}

fn assert_shows(lineage: &LineageSubsystem, expected: &[(&BranchId, [bool; 4])]) {
    let entity = |id| EntityId::new(PartitionId::main(), id, 1);
    let state = lineage.state.read();
    let scope = NamingReadScope::new();
    for (branch, expected) in expected {
        let index = state.name_indexes.read(branch).unwrap().unwrap();
        let groups = state.branch_group_state(branch).unwrap().unwrap();
        let scheme = groups.read(&scope).scheme("test.s").unwrap();
        for (id, live) in (1..=4u8).zip(*expected) {
            assert_eq!(
                index.live_lineage_in(&PersistentNameHolder::Entity(entity(u64::from(id))), &scope),
                live.then_some(LineageId(u64::from(id))),
                "lineage {id} on {branch:?}",
            );
            assert_eq!(
                scheme
                    .header(&AggregateIdentity::from_bytes([id; 32]))
                    .is_some(),
                live,
                "group {id} on {branch:?}",
            );
        }
    }
    scope.settle().unwrap();
}

/// The main branch retires a group, revives it, and retires it again. The
/// historical fork seals only the first retirement. Its child forks before
/// that retirement, so only the first displaced header may be used.
pub(super) fn checkpointed_fork_can_fork_at_earlier_ancestor(
    group: &impl Fn(u8, Option<u8>) -> CommittedGroupTransition,
) {
    let lineage = LineageSubsystem::new();
    let main = BranchId("main".into());
    let first = BranchId("first".into());
    let child = BranchId("child".into());
    let mut revive = group(1, None);
    let assignment = &mut revive.transition.assignments[0];
    let AggregateGroupChange::Born(members) = assignment.change.clone() else {
        unreachable!();
    };
    assignment.change = AggregateGroupChange::Revived(members);
    revive.transition.lineage = BTreeSet::from([GEv::Revived {
        group: assignment.identity,
    }]);
    let mut state = lineage.state.write();
    let deltas = [group(1, None), group(2, Some(1)), revive, group(3, Some(1))];
    for (at, delta) in (1..).zip(deltas) {
        state.record_group_lineage(&main, CommitId(at), vec![delta]);
    }
    drop(state);
    let naming = lineage.naming_basis_binding();
    naming.register_fork_ancestry(first.clone(), main.clone(), CommitId(2));
    let mut filed = CollectedMembers::default();
    let one = checkpoint(&lineage, &[main.clone(), first.clone()], &mut filed);
    naming.register_fork_ancestry(child.clone(), first.clone(), CommitId(1));
    assert_restored_header(&lineage, &child);

    let two = checkpoint(&lineage, &[main, first, child.clone()], &mut filed);
    drop(one);
    let reopened = LineageSubsystem::new();
    reopened.install_cold_naming(
        Arc::new(SelectedDirectory(Arc::downgrade(&two))),
        two.state(),
    );
    assert_restored_header(&reopened, &child);
}

fn assert_restored_header(lineage: &LineageSubsystem, branch: &BranchId) {
    let state = lineage.state.read();
    let groups = state.branch_group_state(branch).unwrap().unwrap();
    let scope = NamingReadScope::new();
    let groups = groups.read(&scope).scheme("test.s").unwrap();
    assert!(groups
        .header(&AggregateIdentity::from_bytes([1; 32]))
        .is_some());
    scope.settle().unwrap();
}
