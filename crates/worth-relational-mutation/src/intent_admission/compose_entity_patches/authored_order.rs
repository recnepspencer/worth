use super::*;
use crate::contracts::identity::data::PartitionId;
use crate::contracts::transactions::data::intents::mutation_intent::DeleteEntityIntent;
use crate::contracts::transactions::data::primitives::TransactionId;
use worth_foundational::facade::{
    AspectContractRevision, AspectIdentity, AspectKey, PortableAspectContractBasis,
};

#[test]
fn composition_replaces_the_first_slot_without_sorting_unrelated_intents() {
    let entity = |slot| EntityId::new(PartitionId::main(), slot, 1);
    let (first, second, deleted) = (entity(9), entity(2), entity(7));
    let operation = |key| PortableAspectPatchOperation::ClearWhole {
        basis: PortableAspectContractBasis::new(
            AspectKey::new(key).unwrap(),
            AspectIdentity(1),
            AspectContractRevision(1),
        ),
    };
    let patch = |id, key| {
        MutationIntent::Entity(EntityMutationIntent::ApplyAspectPatch(
            ApplyEntityAspectPatchIntent::new(id, PortableRecordAspectPatch::new([operation(key)])),
        ))
    };
    let unrelated = MutationIntent::Entity(EntityMutationIntent::Delete(DeleteEntityIntent {
        entity_id: deleted,
    }));
    let mut plan = OwnedNormalizedPlan::empty(TransactionId(1));
    plan.intents_mut().extend([
        patch(first, "z"),
        unrelated.clone(),
        patch(second, "unrelated"),
        patch(first, "a"),
    ]);
    let record = |first, count| RecordGroup {
        first,
        worker_batch: 0,
        count,
        aspects: EntityAspectOperations::default(),
    };
    let mut records = BTreeMap::from([(first, record(0, 2)), (second, record(2, 1))]);
    let operations = &mut records.get_mut(&first).unwrap().aspects;
    operations
        .add(0, AspectMutationMode::RequirePresent, &operation("z"))
        .unwrap();
    operations
        .add(3, AspectMutationMode::RequirePresent, &operation("a"))
        .unwrap();

    write_first_slots(&mut plan, &mut records);

    let [MutationIntent::Entity(EntityMutationIntent::ApplyAspectPatch(composed)), actual_delete, actual_second] =
        plan.plan().merged_intents.as_slice()
    else {
        panic!("composition preserves exactly three authored slots");
    };
    assert_eq!(composed.entity_id, first);
    assert_eq!(
        composed.aspect_patch.operations(),
        [operation("z"), operation("a")]
    );
    assert_eq!(actual_delete, &unrelated);
    assert_eq!(actual_second, &patch(second, "unrelated"));
}
