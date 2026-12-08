use {
    crate::store_durability_fixtures::courtroom_evidence_support::hex,
    crate::store_durability_fixtures::courtroom_evidence_support::inline_placement,
    crate::store_durability_fixtures::courtroom_evidence_support::locator_identities,
    crate::store_durability_fixtures::courtroom_evidence_support::placement_identities,
    crate::store_durability_fixtures::courtroom_evidence_support::publication_barriers,
    crate::store_durability_fixtures::courtroom_evidence_support::reopener_completion,
    crate::store_durability_fixtures::courtroom_evidence_support::segment_files,
    crate::store_durability_fixtures::courtroom_evidence_support::segment_page_bytes,
    crate::store_durability_fixtures::courtroom_evidence_support::writer_completion,
};
use {
    worth_store_testkit::physical_record_journeys::child_process::invocation::run_courtroom_reopener,
    worth_store_testkit::physical_record_journeys::child_process::invocation::run_courtroom_writer,
};

#[test]
fn record_world_survives_fresh_processes() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("store");
    let locators = parent.path().join("sealed-locators.csv");
    let oracle_path = parent.path().join("sealed-workload.csv");
    let oracle = crate::store_durability_fixtures::courtroom_oracle::seal(&oracle_path);
    let writer_stdout = run_courtroom_writer(&root, &locators, &oracle_path);
    let writer =
        worth_store_testkit::scenario_process_evidence::ScenarioProcessEvidence::parse_child(
            &writer_stdout,
            "writer",
        );
    let writer_completion = writer_completion(&writer_stdout);
    let oracle_payload_digest =
        crate::store_durability_fixtures::courtroom_oracle::payload_digest(&locators, &oracle);
    let oracle_point_digest =
        crate::store_durability_fixtures::courtroom_oracle::point_digest(&locators, &oracle);
    let oracle_scan_digest =
        crate::store_durability_fixtures::courtroom_oracle::scan_digest(&locators, &oracle);
    let oracle_records = oracle.len();
    assert_eq!(
        crate::store_durability_fixtures::courtroom_oracle::locator_count(&locators),
        oracle_records
    );

    let reopener_stdout = run_courtroom_reopener(&root, &locators);
    let reopener =
        worth_store_testkit::scenario_process_evidence::ScenarioProcessEvidence::parse_child(
            &reopener_stdout,
            "reopener",
        );
    let reopened = reopener_completion(&reopener_stdout);

    let (inspector_pid, verified) = crate::store_durability_fixtures::observer::verify(&root);
    let format = worth_store_testkit::physical_record_journeys::scenario_configuration::courtroom_configuration().0;
    let walk =
        worth_store_testkit::physical_record_journeys::manifest_fixture::read_current_topology(
            &root,
            format.declaration(),
        )
        .unwrap();
    let first_locator = std::fs::read_to_string(&locators)
        .unwrap()
        .lines()
        .next()
        .map(worth_store_testkit::child_process::locator_codec::decode_locator)
        .unwrap();
    let first_identity = (
        first_locator.encode()[16..32].try_into().unwrap(),
        u64::from_le_bytes(first_locator.encode()[32..40].try_into().unwrap()),
    );
    let prior =
        worth_store_testkit::physical_record_journeys::manifest_fixture::read_retained_topology(
            &root,
            format.declaration(),
            2,
        )
        .unwrap();
    let current_residue_refused = matches!(
        worth_store_testkit::physical_record_journeys::manifest_fixture::read_retained_topology(
            &root,
            format.declaration(),
            walk.root_generation(),
        ),
        Err(error) if error.kind() == worth_store_inspect::InspectionDenialKind::InvalidManifestSelection
    );
    assert!(current_residue_refused);
    let prior_first = inline_placement(&prior, first_identity);
    let current_first = inline_placement(&walk, first_identity);

    assert_eq!(writer_completion.root_generation, reopened.root_generation);
    assert_eq!(writer_completion.root_generation, walk.root_generation());
    assert_eq!(reopened.records, oracle_records);
    assert_eq!(reopened.records, walk.placements().len());
    assert_eq!(reopened.deferred_records, 1);
    assert_eq!(reopened.point_digest, oracle_point_digest);
    assert_eq!(reopened.scan_digest, oracle_scan_digest);
    assert_eq!(verified["records_verified"], oracle_records as u64);
    assert_eq!(
        verified["root_generation"],
        writer_completion.root_generation
    );
    assert_eq!(hex(&walk.payload_digest()), oracle_payload_digest);
    assert!(segment_files(&root) >= 3);
    assert!(walk.manifest_blocks() > 1);
    assert!(segment_page_bytes(&root) >= 64 * 65_536);
    let locator_identity_set = locator_identities(&locators);
    let placement_identity_set = placement_identities(&walk);
    assert_eq!(placement_identity_set, locator_identity_set);
    assert_ne!(writer_completion.positioned_writes, 0);
    // Unreached candidate frames buffer multiple positioned writes per file and
    // synchronize once per touched file before publication, so file barriers
    // cover every synchronized artifact and publication rather than every write.
    assert!(
        writer_completion.file_barriers >= writer_completion.catalog_replacements
            && writer_completion.file_barriers >= segment_files(&root) as u64,
        "file_barriers={} catalog_replacements={} segment_files={}",
        writer_completion.file_barriers,
        writer_completion.catalog_replacements,
        segment_files(&root)
    );
    assert_eq!(writer_completion.catalog_replacements, 12);
    // Each publication makes one catalog replacement (three renames: both
    // root selectors and the catalog), followed by exactly one barrier on
    // their parent directory. Recovery-journal barriers are counted apart.
    let publications = publication_barriers(&writer_stdout);
    assert_eq!(publications.len(), 4);
    for (renames, parent_barriers, _) in &publications {
        assert_eq!((*renames, *parent_barriers), (3, 1), "{publications:?}");
    }
    assert_eq!(
        publications.iter().map(|row| row.0).sum::<u64>(),
        writer_completion.catalog_replacements
    );
    assert_eq!(
        publications.iter().map(|row| row.1 + row.2).sum::<u64>(),
        writer_completion.directory_barriers
    );
    let extent_placements = walk
        .placements()
        .iter()
        .filter(|placement| {
            matches!(
                placement,
                worth_store_physical_format::CurrentPhysicalRecordPlacement::Extent(_)
            )
        })
        .count();
    assert_eq!(extent_placements, 2);
    assert_eq!(prior_first.slot, current_first.slot);
    assert_eq!(prior_first.page, current_first.page);
    assert!(current_first.page_generation > prior_first.page_generation);

    assert_ne!(inspector_pid, writer.process_id());
    assert_ne!(inspector_pid, reopener.process_id());
    worth_store_testkit::physical_record_journeys::scenario_evidence::assert_distinct_processes(&[
        writer, reopener,
    ]);
}
