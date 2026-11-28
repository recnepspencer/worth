//! The authored plan codec carries both clear rosters and quotes their backing.
use super::*;
use contracts::transactions::data::{
    aspect_field_patch::planned_single_field_locator,
    intents::{
        field_authoring_patch::{AspectMutationMode, FieldAuthoringPatch},
        mutation_intent::{EntityMutationIntent, MutationIntent, UpdateEntityFieldsIntent},
    },
    outcomes::plan_artifacts::MergedCommitPlan,
    primitives::TransactionId,
};
use worth_foundational::facade::{AspectFieldLocator, AspectKey, FieldKey};

pub(super) fn assert_wire(quote: impl Fn(&[u8]) -> OwnerAllocation) {
    let mut fields = FieldAuthoringPatch {
        mode: AspectMutationMode::UpsertOptionalOrNoopClear,
        ..Default::default()
    };
    let probe = |fields| {
        let plan = MergedCommitPlan {
            transaction_id: TransactionId(1),
            merged_intents: vec![MutationIntent::Entity(EntityMutationIntent::UpdateFields(
                UpdateEntityFieldsIntent {
                    entity_id: EntityId::new(PartitionId(1), 2, 3),
                    fields,
                },
            ))],
        };
        let bytes = rmp_serde::to_vec_named(&plan).unwrap();
        let storage = quote(&bytes);
        let decoded: MergedCommitPlan = rmp_serde::from_slice(&bytes).unwrap();
        assert_eq!(decoded, plan);
        assert_eq!(rmp_serde::to_vec_named(&decoded).unwrap(), bytes);
        storage
    };
    let empty = probe(fields.clone());
    fields.field_clears.push(planned_single_field_locator(
        AspectKey::new("profile").unwrap(),
        FieldKey::new("note").unwrap(),
    ));
    let field = probe(fields.clone());
    assert!(field.retained >= empty.retained + std::mem::size_of::<AspectFieldLocator>() as u64);
    assert!(field.transient > empty.transient);

    fields.aspect_clears.push(AspectKey::new("badge").unwrap());
    let both = probe(fields);
    assert!(both.retained >= field.retained + std::mem::size_of::<AspectKey>() as u64);
    assert!(both.transient > field.transient);
}
