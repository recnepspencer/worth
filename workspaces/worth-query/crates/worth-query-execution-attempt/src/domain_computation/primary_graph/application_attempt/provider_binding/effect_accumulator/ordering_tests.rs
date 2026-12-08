//! Authored position is independent of record identity sorting and composition.
use super::*;
use worth_foundational::facade::{
    AspectContractRevision, AspectIdentity, AspectKey, PortableAspectContractBasis,
    PortableAspectPatchOperation, PortableRecordAspectPatch,
};
use worth_relational::facade::{
    identity::{EntityId, PartitionId, RelationId},
    transactions::{
        ApplyEntityAspectPatchIntent, DeleteEntityIntent, DeleteRelationIntent,
        EntityMutationIntent, RelationMutationIntent,
    },
};
worth_query_declaration::worth_query_structured_value_binding!(Payload for u64 {
    identity: "effect-order.payload.v1"
});

fn clear(name: &str) -> PortableAspectPatchOperation {
    PortableAspectPatchOperation::ClearWhole {
        basis: PortableAspectContractBasis::new(
            AspectKey::new(name).unwrap(),
            AspectIdentity(1),
            AspectContractRevision(1),
        ),
    }
}
fn patch(id: EntityId, name: &str) -> WorthQueryLoweredProviderEffect {
    mutation(MutationIntent::Entity(
        EntityMutationIntent::ApplyAspectPatch(ApplyEntityAspectPatchIntent::new(
            id,
            PortableRecordAspectPatch::new([clear(name)]),
        )),
    ))
}
fn mutation(intent: MutationIntent) -> WorthQueryLoweredProviderEffect {
    WorthQueryLoweredProviderEffect::Mutation {
        intent,
        steps: vec![],
    }
}
fn delete(id: EntityId) -> MutationIntent {
    MutationIntent::Entity(EntityMutationIntent::Delete(DeleteEntityIntent {
        entity_id: id,
    }))
}
#[test]
fn authored_patches_and_emissions_keep_their_relative_order() {
    let a = EntityId::new(PartitionId::main(), 9, 2);
    let b = EntityId::new(PartitionId::main(), 9, 1);
    let single = EntityId::new(PartitionId::new(7), 9, 1);
    let deleted = EntityId::new(PartitionId::main(), 20, 1);
    let edge = MutationIntent::Relation(RelationMutationIntent::Delete(DeleteRelationIntent {
        relation_id: RelationId::new(PartitionId::main(), 31, 2),
    }));
    let effects = vec![
        patch(a, "a-first"),
        mutation(delete(deleted)),
        WorthQueryLoweredProviderEffect::Emission(WorthQueryApplicationEmission::new::<Payload>(
            "first", 11,
        )),
        mutation(edge.clone()),
        patch(b, "b-first"),
        patch(single, "single"),
        patch(a, "a-last"),
        WorthQueryLoweredProviderEffect::Emission(WorthQueryApplicationEmission::new::<Payload>(
            "last", 22,
        )),
        patch(b, "b-last"),
        mutation(delete(single)),
    ];
    let (batch, emissions, _) = materialize_commit_projections(effects.into_iter()).unwrap();
    let intent = |id, name| match patch(id, name) {
        WorthQueryLoweredProviderEffect::Mutation { intent, .. } => intent,
        _ => unreachable!(),
    };
    assert_eq!(
        batch.intents,
        vec![
            intent(a, "a-first"),
            delete(deleted),
            edge,
            intent(b, "b-first"),
            intent(single, "single"),
            intent(a, "a-last"),
            intent(b, "b-last"),
            delete(single),
        ]
    );
    assert_eq!(emissions.len(), 2);
    assert_eq!(
        (emissions[0].effect(), emissions[0].payload::<u64>()),
        ("first", Some(&11))
    );
    assert_eq!(
        (emissions[1].effect(), emissions[1].payload::<u64>()),
        ("last", Some(&22))
    );
}
