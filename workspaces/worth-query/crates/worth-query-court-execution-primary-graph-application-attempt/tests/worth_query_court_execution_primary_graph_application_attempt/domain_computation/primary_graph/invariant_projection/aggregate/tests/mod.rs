//! Real-reader evidence for Native aggregate selection, refusals and branch isolation.

use crate::domain_computation::primary_graph::invariant_projection::aggregate::tests::world::AggregateWorld;
use worth_query_execution::facade::domain_computation::WorthQueryInvariantAggregateDenialKind;

#[test]
fn committed_reads_select_native_generations_before_and_after_edits() {
    let world = AggregateWorld::values([7]);
    world
        .with_host_advancement(|phase| {
            let custody = phase.test_host_request_for_test();
            for expected in [7, 11] {
                if expected == 11 {
                    world.replace_amount(&world.fixture_phase(&custody), "source-0", expected);
                }
                let observed = world.observe(&custody);
                assert_eq!(observed.result, Ok((expected, 1)));
                assert_eq!(observed.work.aggregate_lookups(), 1);
                assert_eq!(observed.work.aggregate_cache_hits(), 1);
                assert_eq!(observed.work.aggregate_rebuild_input_rows(), 0);
                assert_eq!(observed.work.adjacency_edges_inspected(), 0);
            }
        })
        .unwrap();
}

#[test]
fn a_single_projection_work_unit_selects_the_native_aggregate() {
    let host = worth_query_testkit_execution_primary_graph_application_attempt_2::test_request_policy::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&host);
    let world = AggregateWorld::values([3, 4]);
    let before_lookup = world.observe_bounded(&execution, 0);
    assert!(before_lookup.exhausted);
    assert_eq!(
        before_lookup.denial,
        Some(WorthQueryInvariantAggregateDenialKind::WorkBudgetExceeded)
    );
    assert_eq!(before_lookup.work.aggregate_lookups(), 0);

    let selected = world.observe_bounded(&execution, 1);
    assert!(!selected.exhausted, "{:?}", selected.denial);
    assert_eq!(selected.denial, None);
    assert_eq!(selected.work.aggregate_lookups(), 1);
    assert_eq!(selected.work.aggregate_cache_hits(), 1);
    assert_eq!(selected.work.adjacency_edges_inspected(), 0);
}

#[test]
fn overflow_missing_scalar_and_ambiguous_source_refuse_from_the_native_index() {
    use WorthQueryInvariantAggregateDenialKind as Denial;
    for (world, expected) in [
        (
            AggregateWorld::ambiguous(7),
            Denial::AmbiguousSourceRelation,
        ),
        (AggregateWorld::missing_value(), Denial::InvalidScalar),
        (
            AggregateWorld::values([i64::MAX, 1]),
            Denial::ArithmeticOverflow,
        ),
    ] {
        world
            .with_host_advancement(|phase| {
                let custody = phase.test_host_request_for_test();
                for _ in 0..2 {
                    let observed = world.observe(&custody);
                    assert_eq!(observed.result, Err(expected));
                    assert_eq!(observed.work.aggregate_cache_hits(), 1);
                    assert_eq!(observed.work.adjacency_edges_inspected(), 0);
                    assert_eq!(observed.work.field_reads(), 0);
                }
            })
            .unwrap();
    }
}

#[test]
fn a_fork_summarizes_only_its_own_contributions_after_its_parent_moves_on() {
    let world = AggregateWorld::values([3, 4]);
    let main = world.main_branch();
    world
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();

            let (first, second) = (
                world.source(&world.fixture_phase(&host_custody), "source-0"),
                world.source(&world.fixture_phase(&host_custody), "source-1"),
            );
            let removed = world.contribution(&world.fixture_phase(&host_custody), second);
            let fork = world.fork(&world.fixture_phase(&host_custody), main);
            // The parent drops a contribution after the fork, then the fork commits
            // last, so the fork reads at a version newer than the parent's removal.
            world.remove_relation_on(&world.fixture_phase(&host_custody), main, removed);
            world.replace_amount_on(&world.fixture_phase(&host_custody), fork, first, 5);

            assert_eq!(
                world.observe_on(&world.fixture_phase(&host_custody), fork),
                Ok((9, 2))
            );
            assert_eq!(
                world.observe_on(&world.fixture_phase(&host_custody), main),
                Ok((3, 1))
            );
        })
        .expect("the fixture block owns its installed host call")
}

#[path = "world/mod.rs"]
pub mod world;

#[test]
fn pre_r4b_readmission_accepts_an_absent_aggregate_catalog_and_binds_exact_upgrades() {
    use self::world::AggregateSchema;
    use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::root::index_installation::{
        install_primary_graph_indexes, register_primary_graph_indexes, IndexInstallationPosture,
    };
    use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::installed_schema_layout;
    use worth_relational::facade::indexes::DerivedIndexKind;
    use worth_relational::facade::runtime::RelationalRuntimeApi;

    let (mut layout, _) = installed_schema_layout::<AggregateSchema>();
    let runtime = RelationalRuntimeApi::builder().build().unwrap();
    let mut aggregate = None;
    install_primary_graph_indexes(&mut layout, |definition| {
        if matches!(
            definition.kind,
            DerivedIndexKind::IncomingRelationFieldAggregate { .. }
        ) {
            assert!(aggregate.replace(definition.clone()).is_none());
            return Ok(definition);
        }
        Ok(runtime.index_authority().register(definition).unwrap())
    })
    .unwrap();

    let before = runtime
        .index_access()
        .definition_lookup_snapshot()
        .definition_count();
    let (mut recovered, _) = installed_schema_layout::<AggregateSchema>();
    let require_recovered = IndexInstallationPosture::RequireRecovered;
    register_primary_graph_indexes(&mut recovered, &runtime, require_recovered).unwrap();
    assert_eq!(recovered.incoming_sum_index_ids().next(), None);
    assert_eq!(
        runtime
            .index_access()
            .definition_lookup_snapshot()
            .definition_count(),
        before
    );

    let expected = aggregate.unwrap();
    runtime
        .index_authority()
        .register(worth_relational::facade::indexes::DerivedIndexDefinition {
            branch_scoped: false,
            ..expected.clone()
        })
        .unwrap();
    let denial =
        register_primary_graph_indexes(&mut recovered, &runtime, require_recovered).unwrap_err();
    assert!(denial.contains(&expected.name));

    let installed = runtime.index_authority().register(expected).unwrap();
    register_primary_graph_indexes(&mut recovered, &runtime, require_recovered).unwrap();
    assert_eq!(
        recovered.incoming_sum_index_ids().collect::<Vec<_>>(),
        [installed.index_id]
    );
}
