//! Draft suffix intents and final lowering share application placement.
use super::*;
use crate::domain_computation::primary_graph::{
    application_attempt::{CompletedFactRoutes, WorthQueryApplicationCreationPartition},
    application_checkpoint::facts::FactPayload,
    StorageControl,
};
use worth_foundational::facade::{
    AspectFieldLocator, AspectKey, AspectValue, CanonicalFieldPath, FieldKey, LocatorAuthority,
};
use worth_relational::facade::{
    identity::{EntityId, KindId},
    transactions::{CreateIntent, EntityReference},
};

#[test]
fn contextual_creation_and_incremental_relation_keep_final_partition() {
    let issued = PartitionId::new(3);
    let context = PartitionId::new(7);
    let creation = WorthQueryApplicationCreationPartition::Context(context);
    let mut effects = [
        WorthQueryApplicationRealizedEffect::CreateEntity {
            kind: KindId::new(1),
            key: "context-child".into(),
            fields: Default::default(),
            secret_fields: None,
            partition: creation,
        },
        WorthQueryApplicationRealizedEffect::CreateRelation {
            kind: KindId::new(2),
            key: "existing-endpoints".into(),
            from: EntityReference::Existing(EntityId::new(context, 1, 1)),
            to: EntityReference::Existing(EntityId::new(issued, 2, 1)),
            fields: Default::default(),
        },
    ];
    let policy = worth_execution::ExecutionAllocationPolicy::SystemAllocation;
    let facts = CompletedFactRoutes::from_facts(
        FactPayload::from(std::sync::Arc::from([])),
        StorageControl::new(policy, None),
    )
    .unwrap();
    let contracts = |_: &str, _: &worth_foundational::facade::AspectKey| None;
    use super::super::{application_mutation_partition, prepare_savepoint_batch};
    let initial = prepare_savepoint_batch(issued, &contracts, &facts, &effects[..1]).unwrap();
    let placed = application_mutation_partition(issued, Some(creation));
    let (revised, suffix) = lower(placed, &contracts, &facts, &effects, &BTreeSet::new(), 1)
        .expect("incremental savepoint suffix");
    assert!(revised.is_empty());
    let [MutationIntent::Create(CreateIntent::Relation(relation))] = suffix.intents.as_slice()
    else {
        panic!("the suffix must create exactly one relation");
    };
    assert_eq!(relation.partition_id, context);
    let final_batch = prepare_savepoint_batch(issued, &contracts, &facts, &effects).unwrap();
    assert_eq!(&final_batch.intents[..1], initial.intents);
    assert_eq!(&final_batch.intents[1..], suffix.intents);
    let WorthQueryApplicationRealizedEffect::CreateRelation { fields, .. } = &mut effects[1] else {
        unreachable!("fixture authors one relation");
    };
    let locator = AspectFieldLocator::new(
        LocatorAuthority::Planned,
        AspectKey::new("relation").unwrap(),
        CanonicalFieldPath::single(FieldKey::new("order").unwrap()),
    );
    fields.insert(locator, AspectValue::UInt64(5));
    let revised_full = prepare_savepoint_batch(issued, &contracts, &facts, &effects).unwrap();
    let (revised, suffix) = lower(
        placed,
        &contracts,
        &facts,
        &effects,
        &BTreeSet::from([1]),
        2,
    )
    .expect("incremental revision of the staged relation");
    assert_ne!(revised_full.intents[1], final_batch.intents[1]);
    assert_eq!(revised, vec![(1, revised_full.intents[1].clone())]);
    assert!(suffix.intents.is_empty());
}
