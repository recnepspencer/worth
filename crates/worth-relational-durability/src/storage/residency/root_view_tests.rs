use super::*;

#[test]
fn full_admission_reuses_verified_content_without_recloning_regions() {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let fixture = region_with_history();
        let authority = RelationalRegionKindAuthority::default();
        authority
            .bind_for_request(
                fixture_lane,
                [(fixture.cold.partition_id, fixture.cell.clone())],
                &worth_execution::ExecutionRequest::serial(
                    &worth_harness::facade::execution_fixture::serial_request(),
                ),
            )
            .unwrap();
        let host = worth_harness::facade::execution_fixture::serial_request();
        let execution = worth_execution::ExecutionRequest::serial(&host);
        let first = fixture
            .cell
            .demand_full(&execution, 1 << 24, Some(&authority))
            .unwrap();
        let second = fixture
            .cell
            .demand_full(&execution, 1 << 24, Some(&authority))
            .unwrap();
        assert!(
        Arc::ptr_eq(&first.retained_region_for_test(), &second.retained_region_for_test()),
        "embedded expansion must reuse each verified region, rather than rebuilding it per demand"
    );
    })
}

#[test]
fn a_shared_full_load_requires_a_separate_admitted_view_for_each_root() {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let fixture = region_with_history();
        let make_root_view = || {
            let authority = Arc::new(RelationalRegionKindAuthority::default());
            authority
                .bind_for_request(
                    fixture_lane,
                    [(fixture.cold.partition_id, fixture.cell.clone())],
                    &worth_execution::ExecutionRequest::serial(
                        &worth_harness::facade::execution_fixture::serial_request(),
                    ),
                )
                .unwrap();
            RelationalRegionRetention::new(fixture.cell.clone(), Some(authority))
        };
        let first = make_root_view();
        let second = make_root_view();
        let host = worth_harness::facade::execution_fixture::serial_request();
        let execution = worth_execution::ExecutionRequest::serial(&host);
        let (first_scope, second_scope) = (worth_relational_storage::internal_port::storage::residency::OperationResidency::new(), worth_relational_storage::internal_port::storage::residency::OperationResidency::new());
        let first_full = first.demand_full(&first_scope, &execution, 1 << 24).unwrap();
        let reads = fixture.source.reads.load(Ordering::SeqCst);
        assert!(reads > 0 && reads < fixture.head_member_reads() + 3);
        assert!(
            fixture.cell.lease_resident_full().unwrap().is_none(),
            "a raw full load is not a root-qualified serving view"
        );
        let second_full = second.demand_full(&second_scope, &execution, 1 << 24).unwrap();
        assert_eq!(
            fixture.source.reads.load(Ordering::SeqCst),
            reads,
            "roots share the member load"
        );
        for view in [first_full.full_view(), second_full.full_view()] {
            assert_eq!(
                view.partition()
                    .entity_arena
                    .metadata_history_at(fixture.entity.slot_index())
                    .unwrap()
                    .len(),
                fixture.expected_history
            );
            assert_eq!(
                view.full_view_commitment_for_test()
                    .digest(fixture.entity.partition_id),
                fixture.expected_digest
            );
        }
    })
}

#[test]
fn sparse_custody_refuses_a_foreign_cell_and_latches_proven_damage() {
    use worth_relational_storage::internal_port::storage::residency::chunked::slot_range::SlotDomain;
    use worth_relational_storage::internal_port::storage::residency::working_set::{
        ResidencyPoolKind, WorkingSetAccountant,
    };
    with_reconstruction_fixture_for_test(|lane| {
        let fixture = region_with_history();
        let host = worth_harness::facade::execution_fixture::serial_request();
        let execution = worth_execution::ExecutionRequest::serial(&host);
        let budget = contracts::config::data::residency_budget::ResidencyBudget {
            head_working_set_bytes: 1 << 24,
            historical_working_set_bytes: 1 << 24,
            max_in_flight_fill_bytes: 1 << 24,
            streaming_window_bytes: 4096,
        };
        fixture
            .cell
            .bind_working_set(&WorkingSetAccountant::new(budget), ResidencyPoolKind::Head)
            .unwrap();
        let rows = [(SlotDomain::Entity, fixture.entity.slot_index() as u64)];
        let refused = |failure: RelationalResidencyDemandFailure| match failure {
            RelationalResidencyDemandFailure::StorageUnavailable(failure) => failure.cause,
            other => panic!("typed storage refusal: {other:?}"),
        };
        // The root's authority names another cell for this partition.
        let foreign = RelationalRegionKindAuthority::default();
        let other = RelationalRegionResidency::cold(fixture.cold.clone()).unwrap();
        foreign
            .bind_for_request(lane, [(fixture.cold.partition_id, other)], &execution)
            .unwrap();
        let demand = fixture
            .cell
            .demand_sparse(&execution, None, &rows, 1 << 24, Some(&foreign));
        assert_eq!(refused(demand.unwrap_err()), Cause::IntegrityMismatch);
        assert_eq!(fixture.source.reads.load(Ordering::SeqCst), 0);

        fixture.source.corrupt.store(true, Ordering::SeqCst);
        let demand = fixture
            .cell
            .demand_sparse(&execution, None, &rows, 1 << 24, None);
        assert_eq!(refused(demand.unwrap_err()), Cause::IntegrityMismatch);
        fixture.source.corrupt.store(false, Ordering::SeqCst);
        let reads = fixture.source.reads.load(Ordering::SeqCst);
        let demand = fixture
            .cell
            .demand_sparse(&execution, None, &rows, 1 << 24, None);
        assert_eq!(refused(demand.unwrap_err()), Cause::IntegrityMismatch);
        assert_eq!(
            fixture.source.reads.load(Ordering::SeqCst),
            reads,
            "the latched damage refuses without another read"
        );
    })
}
