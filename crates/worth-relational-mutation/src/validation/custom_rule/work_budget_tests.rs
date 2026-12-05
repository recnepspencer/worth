use std::num::NonZeroU64;
use std::sync::Arc;

use super::{structural_views::StructuralRelationView, CustomInvariantWorkMeter};
use crate::validation::engine::state_view::InvariantStateView;
use std::collections::BTreeMap;
use worth_relational_contracts::internal_port::identity::data::primitives::{
    PartitionId, VersionId,
};
use worth_relational_contracts::internal_port::identity::data::record_ids::EntityId;
use worth_relational_contracts::internal_port::validation::data::descriptor::CustomInvariantAccessContract;
use worth_relational_storage::internal_port::storage::overlay::partition::PartitionState;

#[test]
fn all_kind_adjacency_admits_candidate_scan_before_access_filtering() {
    let host = worth_harness::facade::execution_fixture::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&host);
    let (partitions, source) = relation_budget_state();
    let state = InvariantStateView::new(&partitions, VersionId(1));
    for (limit, charged, admitted) in [(3, 1, false), (4, 4, true)] {
        let work = CustomInvariantWorkMeter::new(NonZeroU64::new(limit));
        let relations = StructuralRelationView::new(
            state.clone(),
            execution,
            work.clone(),
            Arc::new(CustomInvariantAccessContract::default()),
        );
        if admitted {
            assert!(relations
                .outgoing_relations_for_entity(source)
                .unwrap()
                .is_empty());
            assert!(!work.exceeded());
        }
        assert!(relations.outgoing_relations_for_entity(source).is_err());
        assert!(work.exceeded());
        assert_eq!(
            relations.entity_kind(source),
            Err(super::StructuralReadError::WorkBudgetExceeded)
        );
        assert_eq!(work.consumed().get(), charged);
    }
}

#[test]
fn pure_invariant_observers_preserve_original_serial_and_leased_interruption() {
    use super::{
        CustomInvariantExecutionContext, CustomInvariantInterruption as Stop,
        CustomInvariantScopePlanner, PreparedCustomInvariantScope,
    };
    use worth_relational_contracts::internal_port::config::data::runtime_config::RelationalRuntimeConfig;
    use crate::runtime::state::subsystems::schema_contract_runtime::SchemaContractRuntimeSubsystem;
    use worth_relational_branch::internal_port::runtime::state::subsystems::services::instrumentation::RuntimeInstrumentation;
    use crate::validation::engine::{
        InvariantObservation, InvariantRuntimeInputs, InvariantRuntimeView,
    };
    use worth_execution::{CancellationSource, ExecutionRequest, LeaseRequest};
    use worth_foundational::{
        DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
    };

    let (partitions, source) = relation_budget_state();
    let observation = InvariantObservation::committed_branch(&partitions);
    let current = VersionId(1);
    let config = Arc::new(RelationalRuntimeConfig::default());
    let contracts = SchemaContractRuntimeSubsystem::for_schema(
        &config.schema.registry,
        &[],
        Default::default(),
        Default::default(),
        1,
        true,
    );
    let instrumentation = RuntimeInstrumentation::new();
    let view = InvariantRuntimeView::from_inputs(InvariantRuntimeInputs {
        selected_registry: worth_relational_branch::internal_port::schema::registry_custody::SchemaRegistryCustody::Runtime(config.clone()),
        prior_registry: None,
        commit_work_budget: None,
        config,
        schema_contract_runtime: Arc::new(contracts),
        instrumentation: &instrumentation,
        current_version_id: current,
        entity_count: 2,
        relation_count: 1,
        version_depth: 1,
        snapshot_pressure: false,
    });
    for leased in [false, true] {
        for expected in [Ok(()), Err(Stop::Cancelled), Err(Stop::DeadlineElapsed)] {
            let cancellation = CancellationSource::new();
            let deadline = (expected == Err(Stop::DeadlineElapsed)).then(|| {
                let clock = worth_execution::MonotonicClock::system();
                clock.deadline_at(clock.now())
            });
            let serial = worth_harness::facade::execution_fixture::serial_request()
                .with_cancellation(cancellation.token())
                .with_deadline(deadline.clone());
            let lease = worth_harness::facade::execution_fixture::test_execution_authority()
                .request_lease(LeaseRequest {
                    policy: ExecutionRequestPolicy::new(
                        ExecutionPosture::Serial,
                        DeterminismContract::CanonicalBitwise,
                        ExecutionBudget::new(std::num::NonZeroUsize::MIN, None, Some(100_000)),
                    ),
                    cancellation: cancellation.token(),
                    deadline,
                })
                .unwrap();
            let execution = if leased {
                ExecutionRequest::leased(&lease)
            } else {
                ExecutionRequest::serial(&serial)
            };
            let access = Arc::new(CustomInvariantAccessContract {
                read_entity_kinds: vec![
                    worth_relational_contracts::internal_port::identity::data::primitives::KindId(
                        1,
                    ),
                ],
                ..Default::default()
            });
            let work = CustomInvariantWorkMeter::new(None);
            let scope =
                PreparedCustomInvariantScope::capture(&observation, current, None, &access, &work);
            let planner = CustomInvariantScopePlanner::new_at_current_version(
                &view,
                execution,
                &observation,
                current,
                current,
                &scope,
                work.clone(),
                access.clone(),
            );
            let context = CustomInvariantExecutionContext::new(
                &view,
                execution,
                &observation,
                current,
                current,
                &scope,
                None,
                work.clone(),
                access,
            );
            assert_eq!(
                context.relations().entity_kind(source).unwrap(),
                worth_relational_contracts::internal_port::identity::data::primitives::KindId(1)
            );
            if expected == Err(Stop::Cancelled) {
                cancellation.cancel();
            }
            let charged = work.charged_work();
            assert_eq!(planner.check_live(), expected);
            assert_eq!(context.check_live(), expected);
            let cancelled = || context.check_live().is_err();
            assert_eq!(cancelled(), expected.is_err());
            assert_eq!(
                work.charged_work(),
                charged,
                "pure observers cannot charge rule work"
            );
            assert_eq!(lease.charged_memory_bytes(), 0);
        }
    }
}

#[test]
fn kind_adjacency_work_is_independent_of_other_kinds() {
    use super::StructuralReadError;
    use crate::contracts::identity::data::primitives::KindId;
    use worth_foundational::facade::RelationDirection;
    use worth_relational_storage::internal_port::storage::overlay::{
        access::OverlayStateView, small_relation_partition::relation_partition_for_test,
        working_state::mutation_tracking::WorkingStateFixturePort as _,
        working_state::WorkingState,
    };

    let host = worth_harness::facade::execution_fixture::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&host);
    let id = PartitionId::main();
    let kind = KindId(3);
    let access = Arc::new(CustomInvariantAccessContract {
        read_relation_kinds: vec![KindId(2), kind],
        read_entity_kinds: vec![KindId(1)],
        ..Default::default()
    });
    for (before, after) in [
        (None, None),
        (Some(0), Some(0)),
        (None, Some(0)),
        (Some(0), None),
        (Some(0), Some(1)),
    ] {
        let units = [10, 50, 500].map(|degree| {
            let fixture = |anchor: Option<usize>| {
                let edges = (1..=degree)
                    .flat_map(|leaf| [(0, leaf, KindId(2)), (leaf, 0, KindId(2))])
                    .chain(anchor.map(|slot| (slot, slot, kind)))
                    .collect::<Vec<_>>();
                let (partition, entities, ids) =
                    relation_partition_for_test(id, degree + 1, &edges);
                (
                    BTreeMap::from([(id, partition)]),
                    entities,
                    ids.get(2 * degree).copied(),
                )
            };
            let (committed, entities, old) = fixture(before);
            let (candidate, _, new) = fixture(after);
            let policy = candidate[&id].adjacency_policy.clone();
            let mut staged = WorkingState::working_state_for_test(candidate, policy);
            if let Some(relation) = old.or(new) {
                staged.mark_relation_slot_touched_for_test(id, relation.slot_index());
            }
            let proposed = OverlayStateView::new(&committed, &staged);
            let work = CustomInvariantWorkMeter::new(None);
            for (state, expected) in [
                (
                    InvariantStateView::new(&committed, VersionId(1)),
                    old.filter(|_| before == Some(0)),
                ),
                (
                    InvariantStateView::new(&proposed, VersionId(2)),
                    new.filter(|_| after == Some(0)),
                ),
            ] {
                let view =
                    StructuralRelationView::new(state, execution, work.clone(), access.clone());
                for direction in [RelationDirection::Incoming, RelationDirection::Outgoing] {
                    assert_eq!(
                        view.adjacency(kind, entities[0], direction)
                            .unwrap()
                            .as_slice(),
                        expected.as_slice()
                    );
                    assert_eq!(
                        view.adjacency(KindId(4), entities[0], direction),
                        Err(StructuralReadError::OutsideDeclaredAccess)
                    );
                }
            }
            work.charged_work()
        });
        eprintln!("Native adjacency work at 10, 50, and 500 Next links ({before:?} to {after:?}): {units:?}");
        assert_eq!(units, [units[0]; 3]);
    }
}

fn relation_budget_state() -> (BTreeMap<PartitionId, PartitionState>, EntityId) {
    let id = PartitionId::main();
    let graph =
        worth_relational_storage::internal_port::storage::overlay::small_relation_partition::small_relation_partition_for_test(
            id, true,
        );
    (BTreeMap::from([(id, graph.partition)]), graph.source)
}
