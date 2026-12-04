//! The retained source roster is charged for every source a prefix edits.
use super::*;
use contracts::identity::data::primitives::PartitionId;
use worth_relational_mutation::internal_port::mvcc::transaction::normalized_plan::slots;

fn id(slot: u64) -> EntityId {
    EntityId::new(PartitionId::main(), slot, 1)
}

#[test]
fn a_settlement_charges_one_roster_slot_per_named_source() {
    for named in 1..=4 {
        let source = CoupledSource::Settlement {
            dependent_sources: Vec::new(),
            sources: (1..=named).map(id).collect(),
        };
        let count = source.edit_source_count();
        assert_eq!(count, named as usize);
        assert_eq!(
            slots::<EntityId>(count),
            Some(named as usize * std::mem::size_of::<EntityId>()),
        );
    }
    assert_eq!(CoupledSource::Edit(id(1)).edit_source_count(), 1);
    let retirement = CoupledSource::Retirement {
        anchor: id(1),
        birth: CommitId(0),
        co_anchors: Vec::new(),
        roles: Vec::new(),
    };
    assert_eq!(retirement.edit_source_count(), 0);
}
