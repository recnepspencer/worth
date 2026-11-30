//! Same-holder restore, journal refusal, and checkpoint round trips on a historical fork.
use std::sync::Arc;

use super::checkpoint_routes::{checkpoint, SelectedDirectory};
use super::*;
use crate::contracts::history::data::{
    commit_receipt::RelationalCommitReceipt, receipt_parents::ReceiptParents,
};
use crate::contracts::identity::data::primitives::VersionId;
use crate::contracts::lineage::data::events::{
    assemble_lineage_event_record, LineageEventRecordParts, LineageSubject,
};
use crate::contracts::lineage::data::name_resolution::PersistentNameKey;
use crate::contracts::lineage::data::naming::{
    PersistentNameBirthParts, PersistentNameBirthPartsOwnerPort as _, PersistentNameBirthRecord,
    PersistentNameBirthRecordOwnerPort as _, PersistentNameSubjectKind,
};
use crate::lineage::index::{PersistentNameCommittedBatch, PersistentNameIndexDenial};
use crate::lineage::tiered::NamingReadScope;
use crate::runtime::state::subsystems::lineage::LineageSubsystem;
use worth_relational_storage::internal_port::storage::residency::chunked::cold_member_port::CollectedMembers;

pub(super) fn check_rewritten_bindings() {
    for checkpoint_before_fork in [false, true] {
        let lineage = LineageSubsystem::new();
        let main = BranchId("main".into());
        let child = BranchId("child".into());
        let holder = EntityId::new(PartitionId::main(), 1, 1);
        let (l1, l2) = (LineageId(1), LineageId(2));
        let name = PersistentNameIdentity::from_minted_digest([1; 32]);
        let index = restored_index(&main, holder, name, l1, l2);
        lineage
            .state
            .write()
            .name_indexes
            .by_branch
            .insert(main.clone(), BranchNameIndex::Current(index));
        let mut filed = CollectedMembers::default();
        let old = checkpoint_before_fork
            .then(|| checkpoint(&lineage, std::slice::from_ref(&main), &mut filed));
        let naming = lineage.naming_basis_binding();
        let prepared = naming
            .prepare_fork_ancestry(child.clone(), main.clone(), CommitId(1))
            .unwrap();
        naming.install_prepared_fork_ancestry(prepared);

        let ending = unnamed_event(
            4,
            &child,
            CommitId(4),
            LineageEventKind::Retire,
            vec![l1],
            vec![],
        );
        {
            let mut state = lineage.state.write();
            let Some(BranchNameIndex::Current(index)) =
                state.name_indexes.by_branch.get_mut(&child)
            else {
                panic!("expected the fork's index");
            };
            let before = index.fork_to(child.clone(), index.base().cloned());
            let invalid = unnamed_event(
                5,
                &child,
                CommitId(4),
                LineageEventKind::Retire,
                vec![l1],
                vec![],
            );
            let refused = index.apply(
                &PersistentNameCommittedBatch::new(CommitId(4)).with_lineage_events(
                    [ending.clone(), invalid],
                    [],
                    [],
                ),
            );
            assert!(matches!(
                refused,
                Err(PersistentNameIndexDenial::InvalidTransition {
                    detail: "an ending source lineage no longer holds its name",
                    ..
                })
            ));
            assert_eq!(
                *index, before,
                "refused batch must restore forward and reverse slots"
            );
            drop(before);
            index
                .apply(
                    &PersistentNameCommittedBatch::new(CommitId(4)).with_lineage_events(
                        [ending],
                        [],
                        [],
                    ),
                )
                .unwrap();
            if checkpoint_before_fork {
                index.advance_retention_floor(CommitId(4)).unwrap();
            }
            state.bump_branch_generation(&child);
        }
        assert_bindings(&lineage, &main, l2, holder, name, true);
        assert_bindings(&lineage, &child, l2, holder, name, false);
        let sealed = checkpoint(&lineage, &[main.clone(), child.clone()], &mut filed);
        drop(old);
        assert_bindings(&lineage, &child, l2, holder, name, false);
        let reopened = LineageSubsystem::new();
        reopened.install_cold_naming(
            Arc::new(SelectedDirectory(Arc::downgrade(&sealed))),
            sealed.state(),
        );
        assert_bindings(&reopened, &child, l2, holder, name, false);
        assert_bindings(&reopened, &child, l1, holder, name, true);
        assert_bindings(&reopened, &main, l2, holder, name, true);
    }
}

fn restored_index(
    main: &BranchId,
    holder: EntityId,
    name: PersistentNameIdentity,
    original: LineageId,
    restored: LineageId,
) -> PersistentNameBranchIndex {
    let create = assemble_lineage_event_record(LineageEventRecordParts {
        event_id: 1,
        commit: receipt(main, 1),
        branch_id: main.clone(),
        kind: LineageEventKind::Create,
        sources: Vec::new(),
        targets: vec![original],
        subject: LineageSubject::Entity,
        name_birth: Some(PersistentNameBirthRecord::new(
            name,
            PersistentNameSubjectKind::Entity,
            PersistentNameBirthParts::new(
                "test.entity".into(),
                "occ".into(),
                "role".into(),
                Vec::new(),
                Vec::new(),
                false,
            ),
        )),
        kept_name: None,
        relation_id: None,
        entity_id: Some(holder),
    });
    let retire = unnamed_event(
        2,
        main,
        CommitId(2),
        LineageEventKind::Retire,
        vec![original],
        vec![],
    );
    let restore = assemble_lineage_event_record(LineageEventRecordParts {
        event_id: 3,
        commit: receipt(main, 3),
        branch_id: main.clone(),
        kind: LineageEventKind::Restore,
        sources: vec![original],
        targets: vec![restored],
        subject: LineageSubject::Entity,
        name_birth: None,
        kept_name: Some(name),
        relation_id: None,
        entity_id: Some(holder),
    });
    PersistentNameBranchIndex::rebuild_from_log(
        main.clone(),
        None,
        &[
            PersistentNameCommittedBatch::new(CommitId(1)).with_lineage_events(
                [create],
                [(original, holder)],
                [],
            ),
            PersistentNameCommittedBatch::new(CommitId(2)).with_lineage_events([retire], [], []),
            PersistentNameCommittedBatch::new(CommitId(3)).with_lineage_events(
                [restore],
                [(restored, holder)],
                [],
            ),
        ],
    )
    .unwrap()
}

fn assert_bindings(
    lineage: &LineageSubsystem,
    branch: &BranchId,
    id: LineageId,
    holder: EntityId,
    name: PersistentNameIdentity,
    visible: bool,
) {
    let state = lineage.state.read();
    let Some(BranchNameIndex::Current(index)) = state.name_indexes.by_branch.get(branch) else {
        panic!("expected a current index");
    };
    let scope = NamingReadScope::new();
    assert_eq!(
        index.name_of_lineage(id, &scope),
        visible.then_some(PersistentNameKey::Entity(name))
    );
    assert_eq!(
        index.holder_of_lineage(id, &scope).is_some(),
        visible,
        "the holder binding for {id:?} must agree with branch ancestry"
    );
    if visible {
        assert_eq!(
            index.holder_and_name_in(id, &scope),
            Some((PersistentNameHolder::Entity(holder), name))
        );
    }
    scope.settle().unwrap();
}

fn receipt(branch: &BranchId, commit: u64) -> RelationalCommitReceipt {
    RelationalCommitReceipt {
        commit_id: CommitId(commit),
        version_id: VersionId(commit),
        branch_id: branch.clone(),
        parents: ReceiptParents::empty(),
    }
}
