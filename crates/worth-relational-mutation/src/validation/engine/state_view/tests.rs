use worth_relational_storage::internal_port::storage::overlay::working_state::mutation_tracking::WorkingStateFixturePort as _;
use worth_relational_storage::internal_port::storage::partition::adjacency::{AdjacencySet, AdjacencySetFixturePort as _};
use worth_relational_storage::internal_port::storage::substrate::record_arena::arena::slot_lifecycle::RecordArenaFixturePort as _;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};

#[path = "access_fixtures.rs"]
pub mod access_fixtures;
use access_fixtures::{NoSlotEnumerationForRead, NoWorldPartitionEnumeration};
use std::sync::Arc;

use worth_foundational::{
    admit_authoritative_record_aspect_state, aspects, validate_aspect_value, AspectContract,
    AspectContractRevision, AspectIdentity, AspectKey, AspectValue, AuthoritativeRecordAspectState,
    InternedString, ScalarAspectType,
};
use worth_proof::TransitionOutcome;

use crate::contracts::config::data::policies::{AdjacencyBackend, AdjacencyPolicy};
use crate::contracts::identity::data::primitives::{KindId, PartitionId, VersionId};
use crate::contracts::identity::data::record_ids::{EntityId, RelationId};
use worth_relational_storage::internal_port::storage::overlay::access::OverlayStateView;
use worth_relational_storage::internal_port::storage::overlay::partition::{
    EntityWorkingSetLayout, PartitionCloneMode, PartitionState,
};
use worth_relational_storage::internal_port::storage::overlay::working_state::WorkingState;
use worth_relational_storage::internal_port::storage::substrate::record_arena::arena::{
    EntityArena, RelationArena, SlotInit,
};
use worth_relational_storage::internal_port::storage::substrate::record_arena::kinds::{
    EntityRecordKind, RecordKind,
};
use worth_relational_storage::internal_port::storage::substrate::record_arena::values::extra::RelationExtra;
use worth_relational_storage::internal_port::storage::substrate::record_arena::values::RelationEndpoints;

use super::InvariantStateView;

#[test]
fn sparse_speculative_overlay_reads_untouched_entity_truth_from_base_partition() {
    let policy = AdjacencyPolicy {
        backend: AdjacencyBackend::InlineSmallDegreeAdjacency,
        small_degree_inline_capacity: 4,
    };
    let partition_id = PartitionId(1);
    let mut base_partition = PartitionState {
        partition_id,
        adjacency_policy: policy.clone(),
        relation_overlay_is_sparse: false,
        entity_arena: EntityArena::with_capacity(2),
        relation_arena: RelationArena::with_capacity(0),
        adjacency: Default::default(),
        reverse_adjacency: Default::default(),
    };
    let name_contract = scalar_string_contract(AspectKey::new("name").unwrap(), 1);
    let _ = base_partition.entity_arena.push_slot_for_test(SlotInit {
        partition_id,
        kind_id: KindId(1),
        version_id: VersionId(1),
        extra: entity_extra_with_aspect_state(authoritative_string_state(&name_contract, "left")),
    });
    let _ = base_partition.entity_arena.push_slot_for_test(SlotInit {
        partition_id,
        kind_id: KindId(1),
        version_id: VersionId(1),
        extra: EntityRecordKind::empty_extra(),
    });

    let mut base = BTreeMap::new();
    base.insert(partition_id, base_partition);
    let sparse_slots = BTreeMap::from([(partition_id, [1usize].into_iter().collect())]);
    let mut staged = WorkingState::from_touched_partitions_with_layout_and_sparse_slots(
        &base,
        [partition_id],
        policy,
        PartitionCloneMode::EntityOnly,
        EntityWorkingSetLayout::AoSoACandidate { chunk_width: 128 },
        Some(&sparse_slots),
        None,
    );
    staged.mark_entity_slot_touched_for_test(partition_id, 1);
    let overlay = OverlayStateView::new(&base, &staged);
    let state_view = InvariantStateView::new(&overlay, VersionId(1));

    let untouched_entity = EntityId::new(partition_id, 0, 1);
    let aspect_state = state_view
        .entity_aspect_state(untouched_entity)
        .expect("untouched aspect state should read through to base");
    let metadata = state_view
        .entity_metadata(untouched_entity)
        .expect("untouched metadata should read through to base");

    assert!(aspect_state.get(name_contract.key()).is_some());
    assert_eq!(metadata.kind_id, KindId(1));
    assert_eq!(metadata.entity_id, untouched_entity);

    let guarded = NoWorldPartitionEnumeration { state: &overlay };
    let inputs = Arc::new(
        crate::validation::engine::input_preparation::SharedCandidateInputs::sharing_for_test(),
    );
    let guarded_view = InvariantStateView::new(&guarded, VersionId(1)).with_candidate_inputs(
        Some(Arc::clone(&inputs)),
        crate::validation::engine::input_preparation::CandidateInputBasis::Enforcement,
    );
    let mut charged_slots = 0;
    assert_eq!(
        guarded_view
            .touched_visible_entity_ids_with_budget(|units| {
                charged_slots += units;
                true
            })
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        guarded_view
            .touched_visible_entity_ids_with_budget(|units| {
                charged_slots += units;
                true
            })
            .unwrap()
            .len(),
        1
    );
    assert_eq!(charged_slots, 2);
    assert_eq!(inputs.counters().touched_entity_gathers, 1);
    assert_eq!(inputs.counters().touched_partition_gathers, 1);
    assert_eq!(inputs.counters().touched_entity_slot_gathers, 1);

    let guarded = NoSlotEnumerationForRead::new(&overlay);
    let inputs = Arc::new(
        crate::validation::engine::input_preparation::SharedCandidateInputs::sharing_for_test(),
    );
    let guarded_view = InvariantStateView::new(&guarded, VersionId(1)).with_candidate_inputs(
        Some(Arc::clone(&inputs)),
        crate::validation::engine::input_preparation::CandidateInputBasis::Enforcement,
    );
    for _ in 0..2 {
        assert!(guarded_view
            .entity_aspect_state(untouched_entity)
            .and_then(|state| state.get(name_contract.key()))
            .is_some());
    }
    assert_eq!(guarded.entity_slot_checks.load(Ordering::Relaxed), 1);
    assert_eq!(guarded.entity_presence_checks.load(Ordering::Relaxed), 1);
    assert_eq!(inputs.counters().entity_aspect_reads, 1);
    assert_eq!(inputs.counters().reuse_hits, 1);
}

#[test]
fn sparse_speculative_overlay_reads_untouched_relation_truth_from_base_partition() {
    let policy = AdjacencyPolicy {
        backend: AdjacencyBackend::InlineSmallDegreeAdjacency,
        small_degree_inline_capacity: 4,
    };
    let partition_id = PartitionId(1);
    let mut base_partition = PartitionState {
        partition_id,
        adjacency_policy: policy.clone(),
        relation_overlay_is_sparse: false,
        entity_arena: EntityArena::with_capacity(2),
        relation_arena: RelationArena::with_capacity(1),
        adjacency: Default::default(),
        reverse_adjacency: Default::default(),
    };
    let relation_kind_contract =
        scalar_string_contract(AspectKey::new("relation.kind").unwrap(), 2);
    let (left_slot, left_generation, _) =
        base_partition.entity_arena.push_slot_for_test(SlotInit {
            partition_id,
            kind_id: KindId(1),
            version_id: VersionId(1),
            extra: EntityRecordKind::empty_extra(),
        });
    let (right_slot, right_generation, _) =
        base_partition.entity_arena.push_slot_for_test(SlotInit {
            partition_id,
            kind_id: KindId(1),
            version_id: VersionId(1),
            extra: EntityRecordKind::empty_extra(),
        });
    let left = EntityId::new(partition_id, left_slot as u64, left_generation);
    let right = EntityId::new(partition_id, right_slot as u64, right_generation);
    let (relation_slot, relation_generation, _) =
        base_partition.relation_arena.push_slot_for_test(SlotInit {
            partition_id,
            kind_id: KindId(9),
            version_id: VersionId(1),
            extra: RelationExtra::from_unbudgeted_parts(
                Some(RelationEndpoints {
                    source: left,
                    target: right,
                }),
                Some(authoritative_string_state(&relation_kind_contract, "edge")),
            ),
        });
    let relation_id = RelationId::new(partition_id, relation_slot as u64, relation_generation);
    base_partition.adjacency = vec![AdjacencySet::new(&policy), AdjacencySet::new(&policy)].into();
    base_partition.reverse_adjacency =
        vec![AdjacencySet::new(&policy), AdjacencySet::new(&policy)].into();
    base_partition
        .adjacency
        .get_mut(left_slot)
        .expect("fixture adjacency is materialized")
        .insert_adjacent_id_for_test(KindId(9), relation_id);
    base_partition
        .reverse_adjacency
        .get_mut(right_slot)
        .expect("fixture adjacency is materialized")
        .insert_adjacent_id_for_test(KindId(9), relation_id);

    let mut base = BTreeMap::new();
    base.insert(partition_id, base_partition);
    let sparse_slots = BTreeMap::from([(partition_id, [0usize].into_iter().collect())]);
    let sparse_relation_partitions = BTreeSet::from([partition_id]);
    let staged = WorkingState::from_touched_partitions_with_layout_and_sparse_slots(
        &base,
        [partition_id],
        policy,
        PartitionCloneMode::GraphSparseEntities,
        EntityWorkingSetLayout::AoSoACandidate { chunk_width: 128 },
        Some(&sparse_slots),
        Some(&sparse_relation_partitions),
    );
    let overlay = OverlayStateView::new(&base, &staged);
    let state_view = InvariantStateView::new(&overlay, VersionId(1));

    let aspect_state = state_view
        .relation_aspect_state(relation_id)
        .expect("untouched relation aspect state should read through to base");
    let metadata = state_view
        .relation_metadata(relation_id)
        .expect("untouched relation metadata should read through to base");

    assert!(aspect_state.get(relation_kind_contract.key()).is_some());
    assert_eq!(metadata.kind_id, KindId(9));
    assert_eq!(metadata.relation_id, relation_id);
    assert_eq!(metadata.source, left);
    assert_eq!(metadata.target, right);
    assert_eq!(
        state_view.outgoing_relations_for_entity(left),
        [relation_id]
    );
    assert_eq!(
        state_view.incoming_relations_for_entity(right),
        [relation_id]
    );
    assert_eq!(state_view.all_relations_for_entity(left), [relation_id]);
    assert_eq!(state_view.all_relations_for_entity(right), [relation_id]);

    let guarded = NoSlotEnumerationForRead::new(&overlay);
    let inputs = Arc::new(
        crate::validation::engine::input_preparation::SharedCandidateInputs::sharing_for_test(),
    );
    let guarded_view = InvariantStateView::new(&guarded, VersionId(1)).with_candidate_inputs(
        Some(Arc::clone(&inputs)),
        crate::validation::engine::input_preparation::CandidateInputBasis::Enforcement,
    );
    for _ in 0..2 {
        assert!(guarded_view
            .relation_aspect_state(relation_id)
            .and_then(|state| state.get(relation_kind_contract.key()))
            .is_some());
    }
    assert_eq!(guarded.relation_slot_checks.load(Ordering::Relaxed), 1);
    assert_eq!(guarded.relation_presence_checks.load(Ordering::Relaxed), 1);
    assert_eq!(inputs.counters().relation_aspect_reads, 1);
    assert_eq!(inputs.counters().reuse_hits, 1);
}

fn scalar_string_contract(aspect_key: AspectKey, identity: u64) -> AspectContract {
    aspects()
        .contract()
        .for_key(aspect_key)
        .identified_by(AspectIdentity(identity))
        .at_revision(AspectContractRevision(1))
        .scalar(ScalarAspectType::String)
}

fn authoritative_string_state(
    contract: &AspectContract,
    value: &str,
) -> AuthoritativeRecordAspectState {
    let TransitionOutcome::Success(validated) = validate_aspect_value(
        contract,
        AspectValue::String(InternedString::Raw(value.to_string())).into(),
    ) else {
        panic!("test value should validate against scalar string contract");
    };
    let TransitionOutcome::Success(state) = admit_authoritative_record_aspect_state([validated])
    else {
        panic!("test state should admit one validated aspect");
    };
    let (state, _proofs, _basis) = state.into_parts().into_parts();
    state
}

fn entity_extra_with_aspect_state(
    authoritative_aspect_state: AuthoritativeRecordAspectState,
) -> worth_relational_storage::internal_port::storage::substrate::record_arena::values::extra::EntityExtra{
    worth_relational_storage::internal_port::storage::substrate::record_arena::values::extra::EntityExtra::from_unbudgeted_parts(
        None,
        None,
        Some(authoritative_aspect_state),
    )
}

#[test]
fn touched_sidecar_rule_reports_lowest_partition_violation_without_enumerating_world() {
    use crate::contracts::{
        diagnostics::data::artifacts::DiagnosticCode,
        storage::data::read_records::RecordLifecycleState,
        validation::data::{
            execution::InvariantClass, results::InvariantViolationFields, rules::RecordKindTag,
        },
    };
    use crate::validation::engine::{
        context::InvariantExecutionContext,
        evaluator::record_surface_rules::live_record_sidecars::evaluate_live_record_sidecar_rule,
        observation::InvariantObservation,
    };
    use std::sync::OnceLock;

    let make = |partition_id: PartitionId| {
        let mut p = PartitionState {
            partition_id,
            adjacency_policy: AdjacencyPolicy {
                backend: AdjacencyBackend::InlineSmallDegreeAdjacency,
                small_degree_inline_capacity: 4,
            },
            relation_overlay_is_sparse: false,
            entity_arena: EntityArena::with_capacity(1),
            relation_arena: RelationArena::with_capacity(0),
            adjacency: Default::default(),
            reverse_adjacency: Default::default(),
        };
        let (slot, _, _) = p.entity_arena.push_slot_for_test(SlotInit {
            partition_id,
            kind_id: KindId(1),
            version_id: VersionId(1),
            extra: EntityRecordKind::empty_extra(),
        });
        assert_eq!(p.entity_arena.reset_slot(slot), Some(()));
        assert!(p
            .entity_arena
            .set_lifecycle_for_slot(slot, RecordLifecycleState::Live));
        p
    };
    let source = access_fixtures::ResidentNoWorldEnumeration {
        partitions: BTreeMap::from([
            (PartitionId(2), make(PartitionId(2))),
            (PartitionId(9), make(PartitionId(9))),
        ]),
        touched_list: vec![PartitionId(9), PartitionId(2), PartitionId(9)],
    };
    let inst = worth_relational_branch::internal_port::runtime::state::subsystems::services::instrumentation::RuntimeInstrumentation::default();
    let view = crate::validation::engine::test_view::empty_invariant_view(&inst);
    let ctx = InvariantExecutionContext::new(
        &view,
        InvariantObservation::committed_branch(&source),
        view.current_version_id(),
        view.current_version_id(),
        None,
        None,
        Arc::new(OnceLock::new()),
    );
    let v = evaluate_live_record_sidecar_rule(
        &ctx,
        InvariantClass::CommitBoundary,
        &RecordKindTag::Entity,
    )
    .expect("live slot missing kind_id must report sidecar violation");
    assert_eq!(v.code, DiagnosticCode::SidecarConsistencyFailure);
    assert_eq!(
        v.fields,
        InvariantViolationFields::SidecarConsistency {
            partition_id: PartitionId(2),
            slot: 0,
            missing_label: "kind id".to_string(),
        }
    );
}
