//! Value-only full and delta tuples preserve every index entry family.
use super::super::funding::with_budget;
use super::*;
use contracts::history::data::coordinates::{BranchId, CommitId};
use contracts::identity::data::primitives::{PartitionId, VersionId};
use contracts::identity::data::record_ids::{EntityId, RelationId};
use contracts::indexes::data::incoming_relation_aggregate::IncomingRelationAggregateState;
use contracts::indexes::data::related_entity_ordering::RelatedEntityOrderingEntryOwnerPort as _;
use contracts::schema::data::SchemaVersionId;
use contracts::storage::data::authoritative_field_comparison_key::AuthoritativeFieldComparisonKey;
use std::collections::{BTreeMap, BTreeSet};
use worth_execution::SerialMemoryBudget;
use worth_foundational::facade::AspectValue;
use worth_relational_branch::internal_port::indexes::data::incoming_relation_aggregate::IncomingRelationAggregateIndex;
use worth_relational_branch::internal_port::indexes::data::relation_join_index::RelationJoinIndexOwnerPort as _;
use worth_relational_branch::internal_port::indexes::data::*;
use worth_relational_contracts::internal_port as contracts;

fn generations() -> Vec<DerivedIndexGeneration> {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let entity = EntityId::new(PartitionId::main(), 1, 1);
        let other = EntityId::new(PartitionId::main(), 2, 1);
        let relation = RelationId::new(PartitionId::main(), 3, 1);
        let key = AuthoritativeFieldComparisonKey::from_aspect_value(&AspectValue::UInt64(3));
        // A maintained join index carries its leg state, as every real producer writes it.
        let mut join: RelationJoinIndex = BTreeMap::from([(
            RelationJoinKey::new(entity, other),
            vec![RelationJoinEntry::new(entity, relation, relation)],
        )])
        .into();
        let leg = || {
            BTreeMap::from([(
                entity,
                BTreeMap::from([(other, BTreeSet::from([relation]))]),
            )])
        };
        join.install_legs(JoinLegsState::cold(fixture_lane, leg(), leg()));
        let another_source = EntityId::new(PartitionId::main(), 4, 1);
        let another_relation = RelationId::new(PartitionId::main(), 5, 1);
        let mut outgoing = JoinLegState::cold(fixture_lane, leg());
        outgoing.set(another_relation, Some((another_source, other)));
        let aggregate = IncomingRelationAggregateIndex {
            totals: BTreeMap::from([(
                other,
                vec![IncomingRelationAggregateState {
                    sum: i128::from(i64::MAX) + 1,
                    sources: 2,
                    ..Default::default()
                }],
            )])
            .into(),
            outgoing,
        };
        let entries = [
            DerivedIndexEntries::EntityField(BTreeMap::from([(key.clone(), vec![entity])]).into()),
            DerivedIndexEntries::RelationField(BTreeMap::from([(key, vec![relation])]).into()),
            DerivedIndexEntries::RelatedEntityOrdering(
                BTreeMap::from([(
                    entity,
                    vec![RelatedEntityOrderingEntry::new(
                        vec![AspectValue::UInt64(7)],
                        other,
                        relation,
                    )],
                )])
                .into(),
            ),
            DerivedIndexEntries::RelationJoin(join),
            DerivedIndexEntries::IncomingRelationFieldAggregate(aggregate),
        ];
        entries
            .into_iter()
            .enumerate()
            .map(|(ordinal, entries)| {
                let id = ordinal as u64 + 1;
                DerivedIndexGeneration {
                    generation_id: DerivedIndexGenerationId(id),
                    index_id: DerivedIndexId(id),
                    source_commit_id: CommitId(id),
                    source_branch_id: BranchId("original-branch".into()),
                    applicability: DerivedIndexApplicability {
                        branch_id: BranchId("original-branch".into()),
                        version_id: VersionId(id),
                        schema_version: SchemaVersionId(1),
                    },
                    status: DerivedIndexPublicationStatus::Published,
                    entries,
                }
            })
            .collect()
    })
}
#[test]
fn full_and_delta_index_tuples_preserve_all_entry_families() {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let mut expected = generations();
        let mut repeated = expected[0].clone();
        let next = expected.len() as u64 + 1;
        repeated.generation_id = DerivedIndexGenerationId(next);
        repeated.source_commit_id = CommitId(next);
        repeated.applicability.version_id = VersionId(next);
        expected.push(repeated);
        expected.sort_by_key(|generation| (generation.index_id, generation.generation_id));
        let full = DerivedIndexArtifacts::new(expected.clone());
        let delta = DerivedIndexCheckpointArtifacts::capture(
            fixture_lane,
            expected.iter().cloned().map(Arc::new).collect(),
            Vec::new(),
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(&delta).unwrap()["generations"][1]["base_generation_id"],
            1
        );
        let payloads = [
            rmp_serde::to_vec_named(&(&full, None::<DerivedIndexCheckpointArtifacts>, 0_u16))
                .unwrap(),
            rmp_serde::to_vec_named(&(
                DerivedIndexArtifacts::default(),
                Some(delta),
                DerivedIndexCheckpointArtifacts::FORMAT_VERSION,
            ))
            .unwrap(),
        ];
        for payload in payloads {
            let (full, delta, format): (
                DerivedIndexArtifacts,
                Option<DerivedIndexCheckpointArtifacts>,
                u16,
            ) = rmp_serde::from_slice(&payload).unwrap();
            assert!(DerivedIndexCheckpointArtifacts::supports_outer_format(
                format,
                delta.is_some(),
            ));
            let generations = match delta {
                Some(delta) => {
                    assert!(full.is_empty());
                    delta.readmit(fixture_lane).unwrap()
                }
                None => full.into_generations(),
            };
            assert_eq!(generations, expected);
        }
    })
}

#[test]
fn funded_decode_admits_every_entry_family_in_both_tuples() {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let mut expected = generations();
        let aggregate = expected.last().unwrap();
        let repeated_id = aggregate.generation_id.0 + 1;
        let mut repeated = aggregate.clone();
        repeated.generation_id = DerivedIndexGenerationId(repeated_id);
        repeated.source_commit_id = CommitId(repeated_id);
        repeated.applicability.version_id = VersionId(repeated_id);
        let DerivedIndexEntries::IncomingRelationFieldAggregate(index) = &mut repeated.entries else {
            unreachable!("aggregate is the last fixture generation");
        };
        let target = EntityId::new(PartitionId::main(), 2, 1);
        let mut total = *index.totals.get(&target).unwrap().get(0).unwrap();
        total.sum -= 2;
        index.totals = BTreeMap::from([(target, vec![total])]).into();
        expected.push(repeated);
        let lane = fixture_lane;
        let delta = DerivedIndexCheckpointArtifacts::capture(
            lane,
            expected.iter().cloned().map(Arc::new).collect(),
            Vec::new(),
        )
        .unwrap();
        let generations = &serde_json::to_value(&delta).unwrap()["generations"];
        assert_eq!(
            generations[expected.len() - 1]["base_generation_id"],
            repeated_id - 1
        );
        let payloads = [
            rmp_serde::to_vec_named(&(
                DerivedIndexArtifacts::new(expected.clone()),
                None::<DerivedIndexCheckpointArtifacts>,
                0_u16,
            ))
            .unwrap(),
            rmp_serde::to_vec_named(&(
                DerivedIndexArtifacts::default(),
                Some(delta),
                DerivedIndexCheckpointArtifacts::FORMAT_VERSION,
            ))
            .unwrap(),
        ];
        let budget = SerialMemoryBudget::new(Some(16 * 1024 * 1024));
        for payload in payloads {
            let decoded = with_budget(&budget, |work| decode_funded(lane, &payload, work)).unwrap();
            assert_eq!(
                decoded
                    .generations
                    .iter()
                    .map(|generation| generation.as_ref().clone())
                    .collect::<Vec<_>>(),
                expected
            );
            assert!(budget.charged_memory_bytes() > 0);
            drop(decoded);
            assert_eq!(budget.charged_memory_bytes(), 0);
        }
    })
}

#[test]
fn join_leg_state_is_priced_per_decoded_container() {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let entity = EntityId::new(PartitionId::main(), 1, 1);
        let relations: Vec<_> = (0..40)
            .map(|slot| RelationId::new(PartitionId::main(), 10 + slot, 1))
            .collect();
        // Each relation is its own (shared, external) pair: the sparse worst case.
        let leg = || {
            relations
                .iter()
                .enumerate()
                .map(|(ordinal, relation)| {
                    (
                        EntityId::new(PartitionId::main(), 100 + ordinal as u64, 1),
                        BTreeMap::from([(entity, BTreeSet::from([*relation]))]),
                    )
                })
                .collect::<BTreeMap<_, _>>()
        };
        let bare = RelationJoinIndex::default();
        let mut maintained = bare.clone();
        maintained.install_legs(JoinLegsState::cold(fixture_lane, leg(), leg()));
        let budget = SerialMemoryBudget::new(Some(16 * 1024 * 1024));
        let quote = |index: RelationJoinIndex| {
            let wire = rmp_serde::to_vec_named(&DerivedIndexEntries::RelationJoin(index)).unwrap();
            with_budget(&budget, |work| {
                super::super::generation_decode_quote::entries_quote(
                    contracts::durability::canonical_commit_artifact::borrowed_payload::BorrowedPayload(
                        &wire,
                    ),
                    work,
                )
            })
            .unwrap()
        };
        // Per side: 40 outer entries, 40 inner maps and 40 relation sets, each at
        // least one im node of 64 relation-sized slots, plus the inverse map.
        let floor = 2 * 80 * 64 * std::mem::size_of::<RelationId>() as u64;
        assert!(quote(maintained) >= quote(bare) + floor);
    })
}
