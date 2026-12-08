use tempfile::tempdir;

#[test]
fn sealed_commit_wal_step_and_multi_page_root_publication_complete_while_serving() {
    use worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::{
        completed, extent_record_rewrite::read_record, prepare, prepare_records,
    };
    let root = tempdir().unwrap();
    let serving = worth_store_testkit_store::physical_record_journeys::serving_from_initialization(
        &root.path().join("store"),
    );
    let (_, placement, _) = worth_store_testkit_store::physical_record_journeys::configuration();

    // The WAL append and barrier follow the group seal: refusing either
    // would leave the sealed commit unresolved.
    let committed = completed(prepare(&serving, placement, [93; 32], b"sealed-commit").execute());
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
    // Refusing either root publication's new-artifact writes or its
    // multi-page writebacks would park the taken chain and revoke serving.
    let before_writebacks = serving
        .certification_physical_residency()
        .counters()
        .writebacks();
    assert!(
        serving.certification_publish_committed_root(),
        "the WAL-first commit's multi-page root publishes"
    );
    assert!(
        serving
            .certification_physical_residency()
            .counters()
            .writebacks()
            > before_writebacks,
        "multi-page Segment publication must execute offset > 0 frame writeback"
    );

    let record = committed.into_acknowledgment().record_ids().next().unwrap();
    let after = completed(prepare(&serving, placement, [94; 32], b"still-serving").execute());
    assert_eq!(after.persisted_records().len(), 1);
    assert_eq!(read_record(&serving, record), b"sealed-commit");
    for (record_id, expected) in multi_page_records.into_iter().zip(multi_page_payloads) {
        assert_eq!(read_record(&serving, record_id), expected);
    }
    assert!(matches!(
        serving.close_plan().execute(),
        worth_store::physical_runtime::PhysicalStoreCloseOutcome::Closed { .. }
    ));
}
