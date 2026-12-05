#[allow(unused_imports)]
use crate::physical_record_journeys::physical_work::background_retention::*;
use tempfile::tempdir;
use {
    worth_store_testkit_store::physical_record_journeys::physical_work::executor::admitted_write,
    worth_store_testkit_store::physical_record_journeys::physical_work::fixture::mutation_pair::foreground_saturation_fixture,
    worth_store_testkit_store::physical_record_journeys::physical_work::fixture::runtime::serving_from_initialization_with_work_profile,
};

#[test]
fn yielded_checkpoint_and_reclamation_heads_block_foreground_until_admit_or_cancel() {
    let root = tempdir().unwrap();
    let (profile, writes) = foreground_saturation_fixture();
    let serving = serving_from_initialization_with_work_profile(root.path(), profile);
    let [first, second, third, fourth] = writes;
    for (request, bytes) in [first, second, third].into_iter().zip([
        b"write-01".as_slice(),
        b"write-02".as_slice(),
        b"write-03".as_slice(),
    ]) {
        let command = worth_store::physical_runtime::PhysicalExecutorCommand::exact_write(
            admitted_write(&serving, request),
            bytes,
        )
        .unwrap();
        serving.execute_physical_work(command).unwrap();
    }

    assert!(serving.certification_checkpoint_work_yields_for_foreground_pressure());
    assert!(matches!(
        serving.reserve_physical_scheduler_foreground(page_write_lane()),
        Err(worth_store::physical_runtime::RecordSchedulerReservationDenial::OwedBackgroundTurn)
    ));
    serving.certification_cancel_checkpoint_background_head();
    serving
        .reserve_physical_scheduler_foreground(page_write_lane())
        .expect("cancelling the checkpoint head releases the owed turn");

    assert!(serving.certification_reclamation_work_yields_for_foreground_pressure());
    assert!(matches!(
        serving.reserve_physical_scheduler_foreground(page_write_lane()),
        Err(worth_store::physical_runtime::RecordSchedulerReservationDenial::OwedBackgroundTurn)
    ));
    assert!(serving.certification_reclamation_work_admits_when_foreground_is_idle());
    serving
        .reserve_physical_scheduler_foreground(page_write_lane())
        .expect("an admitted reclamation quantum releases the owed turn");

    let command = worth_store::physical_runtime::PhysicalExecutorCommand::exact_write(
        admitted_write(&serving, fourth),
        b"write-04".as_slice(),
    )
    .unwrap();
    serving.execute_physical_work(command).unwrap();
    assert!(matches!(
        serving.close_plan().execute(),
        worth_store::physical_runtime::PhysicalStoreCloseOutcome::Closed { .. }
    ));
}

#[test]
fn denied_synchronous_blob_quantum_releases_its_fairness_head() {
    let root = tempdir().unwrap();
    let (profile, _) = foreground_saturation_fixture();
    let serving = serving_from_initialization_with_work_profile(root.path(), profile);
    assert!(serving.certification_reject_oversized_blob_ingest_quantum());
    for _ in 0..4 {
        serving
            .reserve_physical_scheduler_foreground(page_write_lane())
            .expect("a denied blob attempt must not retain an owed background turn");
    }
    assert!(matches!(
        serving.close_plan().execute(),
        worth_store::physical_runtime::PhysicalStoreCloseOutcome::Closed { .. }
    ));
}

#[test]
fn denied_synchronous_blob_reclaim_quantum_releases_its_fairness_head() {
    let root = tempdir().unwrap();
    let (profile, _) = foreground_saturation_fixture();
    let serving = serving_from_initialization_with_work_profile(root.path(), profile);
    assert!(serving.certification_reject_oversized_blob_reclaim_quantum());
    for _ in 0..4 {
        serving
            .reserve_physical_scheduler_foreground(page_write_lane())
            .expect("a denied reclaim attempt must not retain an owed background turn");
    }
    assert!(matches!(
        serving.close_plan().execute(),
        worth_store::physical_runtime::PhysicalStoreCloseOutcome::Closed { .. }
    ));
}

#[test]
fn foreground_capacity_defers_reclaim_without_consuming_the_foreground_floor() {
    let root = tempdir().unwrap();
    let (profile, _) = foreground_saturation_fixture();
    let serving = serving_from_initialization_with_work_profile(root.path(), profile);
    let configured = serving
        .physical_scheduler_capacity()
        .configured()
        .queue_slots();
    let held = worth_store_io_scheduler::foreground_reservation::ForegroundLaneDeclaration::artifact_metadata_read()
        .with_latency_envelope(worth_store_io_scheduler::foreground_reservation::ForegroundLatencyEnvelope::bounded_interference(
            "reclaim-capacity-blocker",
            1,
        ))
        .with_budget(
            worth_store_io_scheduler::foreground_reservation::ForegroundResourceBudget::new()
                .with_queue_slots(worth_store_io_scheduler::foreground_reservation::QueueSlot::new(configured / 2 + 1).unwrap())
                .with_worker_permits(worth_store_io_scheduler::foreground_reservation::WorkerPermit::new(1).unwrap()),
        );
    let held = serving
        .reserve_physical_scheduler_foreground(held)
        .expect("foreground can consume the background share");
    let before_media = serving.media_counters();
    let before_work = serving.physical_work_counters();
    assert!(serving.certification_blob_reclaim_quantum_denied_by_capacity(4_096));
    assert_eq!(serving.media_counters(), before_media);
    assert_eq!(serving.physical_work_counters(), before_work);
    let ordinary = serving
        .reserve_physical_scheduler_foreground(page_write_lane())
        .expect("a deferred reclaim leaves the foreground floor available");
    drop(ordinary);
    drop(held);
    assert!(matches!(
        serving.close_plan().execute(),
        worth_store::physical_runtime::PhysicalStoreCloseOutcome::Closed { .. }
    ));
}

#[test]
fn denied_synchronous_rebuild_quantum_releases_its_fairness_head() {
    let root = tempdir().unwrap();
    let (profile, _) = foreground_saturation_fixture();
    let serving = serving_from_initialization_with_work_profile(root.path(), profile);
    let (denied, [before_work, after_work], [before_capacity, after_capacity]) =
        serving.certification_reject_oversized_rebuild_read_quantum();
    assert!(denied);
    assert_eq!(
        before_work, after_work,
        "denial must precede work declaration"
    );
    assert_eq!(
        after_work.total(worth_store::physical_runtime::PhysicalWorkCounterStage::Declared),
        0
    );
    assert_eq!(before_capacity.available(), after_capacity.available());
    assert_eq!(before_capacity.active_reservations(), 0);
    assert_eq!(after_capacity.active_reservations(), 0);
    for _ in 0..4 {
        serving
            .reserve_physical_scheduler_foreground(page_write_lane())
            .expect("a denied Rebuild attempt must not retain an owed background turn");
    }
    assert!(matches!(
        serving.close_plan().execute(),
        worth_store::physical_runtime::PhysicalStoreCloseOutcome::Closed { .. }
    ));
}

/// Holds a never-served background head until ordinary foreground is refused
/// its turn, proving a background turn is owed.
fn owe_background_turn(serving: &worth_store::physical_runtime::ServingPhysicalRuntime) {
    serving.certification_note_reclamation_background_head();
    for _ in 0..3 {
        if serving
            .reserve_physical_scheduler_foreground(page_write_lane())
            .is_err()
        {
            break;
        }
    }
    assert_owed(serving);
}

fn assert_owed(serving: &worth_store::physical_runtime::ServingPhysicalRuntime) {
    assert!(matches!(
        serving.reserve_physical_scheduler_foreground(page_write_lane()),
        Err(worth_store::physical_runtime::RecordSchedulerReservationDenial::OwedBackgroundTurn)
    ));
}

#[test]
fn an_owed_background_turn_refuses_no_sealed_commit_wal_step_nor_root_publication() {
    use worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::{
        completed, extent_record_rewrite::read_record, prepare, prepare_records,
    };
    let root = tempdir().unwrap();
    let serving = worth_store_testkit_store::physical_record_journeys::serving_from_initialization(
        &root.path().join("store"),
    );
    let (_, placement, _) = worth_store_testkit_store::physical_record_journeys::configuration();
    owe_background_turn(&serving);

    // The WAL append and barrier follow the group seal: refusing either for
    // the owed turn would leave the sealed commit unresolved.
    let committed = completed(prepare(&serving, placement, [93; 32], b"owed-turn").execute());
    assert_owed(&serving);
    // Append four inline records (< 8 KiB each) in ONE batch so they span at
    // least two 16 KiB pages inside one Segment artifact, forcing root
    // publication to run BOTH offset == 0 (`admit_range`) and offset > 0
    // (`write_back_staged_frame` writeback).
    let multi_page_payloads: Vec<Vec<u8>> = (0..4u8).map(|i| vec![0xA0 + i; 6_000]).collect();
    let payload_refs: Vec<&[u8]> = multi_page_payloads.iter().map(Vec::as_slice).collect();
    let multi_page_records: Vec<_> =
        completed(prepare_records(&serving, placement, [0xB0; 32], &payload_refs).execute())
            .into_acknowledgment()
            .record_ids()
            .collect();
    assert_eq!(multi_page_records.len(), multi_page_payloads.len());
    assert_owed(&serving);
    // Root publication is the drain the owed turn waits for: refusing either
    // its new-artifact writes or its multi-page writebacks would park the
    // taken chain and revoke serving.
    let before_writebacks = serving
        .certification_physical_residency()
        .counters()
        .writebacks();
    assert!(
        serving.certification_publish_committed_root(),
        "the WAL-first commit's multi-page root publishes while the turn is owed"
    );
    assert!(
        serving
            .certification_physical_residency()
            .counters()
            .writebacks()
            > before_writebacks,
        "multi-page Segment publication must execute offset > 0 frame writeback under OwedBackgroundTurn"
    );
    assert_owed(&serving);

    serving.certification_cancel_wal_reclamation_background_head();
    serving
        .reserve_physical_scheduler_foreground(page_write_lane())
        .expect("cancelling the head releases the owed turn");
    let record = committed.into_acknowledgment().record_ids().next().unwrap();
    let after = completed(prepare(&serving, placement, [94; 32], b"still-serving").execute());
    assert_eq!(after.persisted_records().len(), 1);
    assert_eq!(read_record(&serving, record), b"owed-turn");
    for (record_id, expected) in multi_page_records.into_iter().zip(multi_page_payloads) {
        assert_eq!(read_record(&serving, record_id), expected);
    }
    assert!(matches!(
        serving.close_plan().execute(),
        worth_store::physical_runtime::PhysicalStoreCloseOutcome::Closed { .. }
    ));
}
