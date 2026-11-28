//! A chain pin must look up relation fields in the actual retracted image.
use super::*;
use std::collections::BTreeSet;
use worth_foundational::facade::{
    AspectValue, ContractValidationInput, PortableAspectContractBasis,
    PortableAspectPatchOperation, PortableRecordAspectPatch, RelationDirection,
};
use worth_relational::facade::{
    indexes::{DerivedIndexBuildRequest, DerivedIndexDefinition, DerivedIndexId, DerivedIndexKind},
    read::{RelationalRelationFieldLookup, RelationalRelationFieldMatches},
    runtime::{RelationalAppliedCandidateReadIdentity, RelationalPinnedRead},
    storage::AuthoritativeFieldComparisonKey,
    transactions::ApplyRelationAspectPatchIntent,
};

const LINK: KindId = KindId(2);

#[test]
fn pinned_relation_field_lookup_respects_chain_retraction_for_create_patch_and_delete() {
    let request = request();
    let execution = &ExecutionRequest::serial(&request);
    let world = World::new(execution, true, true);
    let (aspect, field) = (aspect_key("label"), field_key("label"));
    let locator = AspectFieldLocator::new(
        LocatorAuthority::Authoritative,
        aspect.clone(),
        CanonicalFieldPath::single(field.clone()),
    );
    let index = world
        .runtime
        .index_authority()
        .register(DerivedIndexDefinition {
            index_id: DerivedIndexId(0),
            name: "chain-relation-field".into(),
            kind: DerivedIndexKind::RelationField {
                field_locator: locator.clone(),
            },
            branch_scoped: false,
            unique_entity_kind: None,
        })
        .unwrap()
        .index_id;
    let build = world.runtime.index_authority().build_for_commit(
        execution,
        DerivedIndexBuildRequest {
            source_commit_id: world
                .runtime
                .history()
                .historical_latest_commit()
                .unwrap()
                .commit_id,
            branch_id: world.runtime.config().history.main_branch.clone(),
            index_ids: vec![index],
        },
    );
    assert!(build.failed_indexes.is_empty());
    let anchors = BTreeSet::from([world.source]);
    let lookup = |pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
                  label: &str|
     -> RelationalRelationFieldMatches {
        let key =
            AuthoritativeFieldComparisonKey::from_aspect_value(&AspectValue::String(label.into()));
        let found = pin
            .lookup_relation_field(
                execution,
                RelationalRelationFieldLookup {
                    index,
                    kind: LINK,
                    locator: &locator,
                    key: &key,
                    direction: RelationDirection::Reverse,
                    anchors: &anchors,
                },
                |_| Ok(()),
            )
            .unwrap();
        assert!(
            found.generation().is_none(),
            "applied images have no committed generation"
        );
        found
    };
    let keys = ["owned-output"];
    let begin = |label| {
        create(keys[0]).push(MutationIntent::Create(CreateIntent::Relation(
            RelationSpec {
                partition_id: PartitionId::main(),
                kind_id: LINK,
                client_key: ClientKey::raw("owned-link"),
                source: EntityReference::Created(CreatedEntityRef {
                    partition_id: PartitionId::main(),
                    kind_id: KindId(1),
                    client_key: ClientKey::raw(keys[0]),
                }),
                target: EntityReference::Existing(world.source),
                fields: string_aspect_field_patch([(aspect.clone(), field.clone(), label)]),
            },
        )))
    };
    world
        .prepare(
            execution,
            &assemble(|execution, candidate| {
                candidate.append_publication(
                    execution,
                    birth(&world, execution, &keys),
                    &none(),
                    vec![begin("first")],
                )?;
                let fresh = candidate.pin_source(execution)?;
                let found = lookup(&fresh, "first");
                assert_eq!(found.matches().len(), 1);
                assert!(lookup(&candidate.pin_chain(execution, 0)?, "first")
                    .matches()
                    .is_empty());
                Ok(())
            }),
        )
        .unwrap();

    let mut txn = begin_main_transaction(&world.runtime);
    txn.push_batch(begin("first"), execution.allocation_policy())
        .unwrap();
    let proposal = txn
        .validate(execution, &world.runtime)
        .unwrap()
        .bind_required_output_publication(
            &world.installed,
            RequiredOutputPublication::Birth {
                admission: world.owner.admit_required_output("owned", [1; 32]),
                absence: Some(world.absence(execution, "owned")),
                meaning: world.meaning("owned"),
                roles: vec![created(keys[0])],
            },
        )
        .unwrap();
    let result = world.publish(execution, proposal);
    let prior = result
        .required_output_publication(&world.installed)
        .unwrap();
    let (_, contract) =
        worth_testkit_relational::aspect_storage::definition::relation_field_aspect(aspect, field);
    for delete in [false, true] {
        world
            .prepare(
                execution,
                &assemble(|execution, candidate| {
                    let baseline = candidate.pin_source(execution)?;
                    let answer = lookup(&baseline, "first");
                    let edge = answer.matches()[0].relation.relation_id;
                    let edit = if delete {
                        RelationMutationIntent::Delete(DeleteRelationIntent { relation_id: edge })
                    } else {
                        RelationMutationIntent::ApplyAspectPatch(ApplyRelationAspectPatchIntent {
                            relation_id: edge,
                            aspect_patch: PortableRecordAspectPatch::new([
                                PortableAspectPatchOperation::SetWhole {
                                    basis: PortableAspectContractBasis::from_contract(&contract),
                                    value: ContractValidationInput::Scalar(AspectValue::String(
                                        "second".into(),
                                    )),
                                },
                            ]),
                        })
                    };
                    candidate.append_publication(
                        execution,
                        preserve(&world, &prior),
                        &none(),
                        vec![update(output(&prior), "edge-changed")
                            .push(MutationIntent::Relation(edit))],
                    )?;
                    let after = candidate.pin_source(execution)?;
                    assert!(lookup(&after, "first").matches().is_empty());
                    assert_eq!(
                        lookup(&after, "second").matches().len(),
                        usize::from(!delete)
                    );
                    let retracted = candidate.pin_chain(execution, 0)?;
                    assert_eq!(lookup(&retracted, "first").matches(), answer.matches());
                    assert!(lookup(&retracted, "second").matches().is_empty());
                    Ok(())
                }),
            )
            .unwrap();
    }
}
