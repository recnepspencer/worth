//! An ordinary Relational writer advances the aggregate selected by Query.
use crate::domain_computation::primary_graph::invariant_projection::aggregate::tests::world::AggregateWorld;
use std::collections::BTreeMap;
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_relational::facade::transactions::AspectFieldPatch;
use worth_relational::facade::transactions::EntityMutationIntent;
use worth_relational::facade::transactions::MutationIntent;
use worth_relational::facade::transactions::UpdateEntityFieldsIntent;
use worth_relational::facade::transactions::WorkerIntentBatch;

#[test]
fn native_publication_advances_query_without_a_query_commit_callback() {
    let world = AggregateWorld::values([7]);
    world
        .with_host_advancement(|phase| {
            let custody = phase.test_host_request_for_test();
            let phase = world.fixture_phase(&custody);
            let healthy = custody.borrowed_request_for_test();
            assert_eq!(world.observe(&custody).result, Ok((7, 1)));
            assert_eq!(world.observe(&custody).work.aggregate_cache_hits(), 1);
            let source = world.source(&phase, "source-0");
            let locator = (*world
                .authority
                .layout_for_test())
                .field_locator_for_test("AggregateSource", select_field::<_, _, _, i64, _, _>(super::AggregateSchemaRecords, super::AggregateSource, super::SourceFacts, "SourceAmount").aspect(), "SourceAmount")
                .unwrap()
                .clone();
            (*world.authority.graph_for_test()).with_runtime_for_test(&healthy, |runtime| {
                let identity = runtime.main_branch_identity();
                let (_, basis) = runtime.observe_branch(&identity).unwrap();
                let mut transaction = runtime
                    .begin_branch_transaction(
                        &basis,
                        worth_relational::facade::mvcc::RelationalTransactionIntent::ordinary(),
                    )
                    .unwrap();
                transaction
                    .push_batch(
                        WorkerIntentBatch::new("aggregate-interrupted-refresh").push(
                            MutationIntent::Entity(EntityMutationIntent::UpdateFields(
                                UpdateEntityFieldsIntent {
                                    entity_id: source,
                                    fields: AspectFieldPatch::from(BTreeMap::from([(
                                        locator,
                                        AspectValue::Int64(11),
                                    )])).into(),
                                },
                            )),
                        ),
                        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                    )
                    .unwrap();
                let committed = transaction.commit(&healthy, runtime).unwrap();
                worth_query_execution::court_doors_for_test::relational_snapshot_release::release_query_snapshot(
                    runtime,
                    &committed.snapshot,
                );
            });
            assert_eq!(world.observe_on(&phase, world.main_branch()), Ok((11, 1)));
        })
        .expect("the aggregate refresh owns its host advancement");
}

#[test]
fn a_discarded_generation_uses_the_bounded_native_projection() {
    use super::{AggregateContribution, SourceAmount};
    use worth_query_execution::facade::domain_computation::WorthQueryInvariantAggregateDenialKind;
    use worth_relational::facade::indexes::DerivedIndexDiscardRequest;

    let world = AggregateWorld::values([7]);
    let host = worth_query_testkit_execution_primary_graph_application_attempt_2::test_request_policy::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&host);
    let layout = world.authority.layout_for_test();
    let relation = layout
        .relation(AggregateContribution::reference().name())
        .unwrap();
    let locator = layout
        .field_locator_for_test(
            "AggregateSource",
            select_field::<_, _, _, i64, _, _>(crate::domain_computation::primary_graph::invariant_projection::aggregate::tests::world::AggregateSchemaRecords, crate::domain_computation::primary_graph::invariant_projection::aggregate::tests::world::AggregateSource, crate::domain_computation::primary_graph::invariant_projection::aggregate::tests::world::SourceFacts, "SourceAmount").aspect(),
            "SourceAmount",
        )
        .unwrap();
    let index = layout.incoming_sum_index(relation.kind, locator).unwrap();
    world
        .authority
        .graph_for_test()
        .with_runtime_for_test(&execution, |runtime| {
            let removed = runtime
                .index_authority()
                .discard_generations(DerivedIndexDiscardRequest::all_bases(index))
                .unwrap();
            assert!(removed.removed_generation_count() > 0);
        });

    let stopped = world.observe_bounded(&execution, 3);
    assert!(stopped.exhausted);
    assert_eq!(
        stopped.denial,
        Some(WorthQueryInvariantAggregateDenialKind::WorkBudgetExceeded)
    );
    assert_eq!(stopped.work.aggregate_rebuild_input_rows(), 1);
    assert_eq!(stopped.work.field_reads(), 0);

    world
        .with_host_advancement(|phase| {
            let observed = world.observe(&phase.test_host_request_for_test());
            assert_eq!(observed.result, Ok((7, 1)));
            assert_eq!(observed.work.aggregate_cache_hits(), 0);
            assert_eq!(observed.work.aggregate_rebuild_input_rows(), 1);
        })
        .unwrap();
}
