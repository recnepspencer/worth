//! A projected name and holder row must restore their reverse bindings on refusal.
use super::*;
use crate::contracts::identity::data::{primitives::PartitionId, record_ids::EntityId};
use crate::contracts::lineage::data::events::LineageEventKind;
use crate::contracts::lineage::data::naming::{
    PersistentNameBirthParts, PersistentNameBirthPartsOwnerPort as _,
    PersistentNameIdentityOwnerPort as _,
};
use crate::lineage::index::{PersistentNameCommittedBatch, PersistentNameIndexDenial};
use crate::lineage::naming_pages::tests::unnamed_retirement_and_group_log_carry::unnamed_event;
use crate::lineage::tiered::NamingReadScope;

pub(super) fn assert_same_holder_rollback() {
    let main = BranchId("main".into());
    let child = BranchId("child".into());
    let entity = EntityId::new(PartitionId::main(), 1, 1);
    let holder = LineageHolder::Entity(entity);
    let name = PersistentNameIdentity::from_minted_digest([1; 32]);
    let key = PersistentNameKey::Entity(name);
    let (l1, l2) = (LineageId(1), LineageId(2));
    let live = |lineage| LiveName {
        target: PersistentNameTarget::Entity {
            name,
            entity,
            lineage,
        },
        carriers: Carriers::new(),
    };
    let origin = NameOrigin::Birth(PersistentNameBirthParts::new(
        "scheme".into(),
        "occurrence".into(),
        "role".into(),
        Vec::new(),
        Vec::new(),
        false,
    ));
    let mut entry = NameEntry::born(CommitId(1), origin, live(l1));
    entry.set_state(CommitId(2), NameState::Ended);
    entry.set_state(CommitId(3), NameState::Live(live(l2)));

    let mut source =
        PersistentNameBranchIndex::over(main, None, Some(CommitId(1)), Some(CommitId(3)), None);
    source.names.insert(key, entry);
    let mut epochs = HolderEpochs::default();
    epochs.insert_epoch(CommitId(1), l1);
    epochs
        .set_ended_at(&(CommitId(1), l1), Some(CommitId(2)))
        .unwrap();
    epochs.insert_epoch(CommitId(3), l2);
    source.holder_lineages.insert(holder, epochs);
    for id in [l1, l2] {
        source.lineage_names.insert(id, key);
        source.lineage_holders.insert(id, holder);
    }

    let mut fork = source.fork_at(child.clone(), CommitId(1)).unwrap();
    let before = fork.encoded_changes();
    let retire = |id| {
        unnamed_event(
            id,
            &child,
            CommitId(4),
            LineageEventKind::Retire,
            vec![l1],
            vec![],
        )
    };
    let batch =
        |events| PersistentNameCommittedBatch::new(CommitId(4)).with_lineage_events(events, [], []);
    assert!(matches!(
        fork.apply(&batch(vec![retire(4), retire(5)])),
        Err(PersistentNameIndexDenial::InvalidTransition {
            detail: "an ending source lineage no longer holds its name",
            ..
        }),
    ));
    assert_eq!(fork.encoded_changes(), before);
    fork.apply(&batch(vec![retire(4)])).unwrap();
    let materialized = fork.materialized_in(None).unwrap();
    let scope = NamingReadScope::new();
    assert_eq!(materialized.holder_of_lineage(l2, &scope), None);
    assert_eq!(materialized.name_of_lineage(l2, &scope), None);
    assert_eq!(materialized.holder_of_lineage(l1, &scope), Some(holder));
    assert_eq!(materialized.name_of_lineage(l1, &scope), Some(key));
    scope.settle().unwrap();
}
