#[allow(unused_imports)]
use crate::physical_blob_journeys::layout_shape_corruption::*;

use {
    worth_store_testkit_store::fixture::admitted_blob_scope,
    worth_store_testkit_store::fixture::placement,
    worth_store_testkit_store::fixture::serving_from_initialization,
    worth_store_testkit_store::fixture::serving_from_open,
};

#[test]
fn resealed_valid_wrong_catalog_cell_width_is_damaged_to_store_and_offline_scrub() {
    let root = tempfile::tempdir().unwrap();
    let scope = admitted_blob_scope("c11.catalog.shape.corrupt");
    let limits =
        worth_store::physical_runtime::BlobReadLimits::new(std::num::NonZeroU64::new(128).unwrap());
    let (object, published) = {
        let serving = serving_from_initialization(root.path());
        let blobs = serving.blobs().unwrap();
        let object = blobs.issue_object_id(limits).unwrap();
        let declaration = worth_store::physical_runtime::BlobIngestDeclaration::new(
            object,
            worth_store::physical_runtime::BlobChunkSize::from_bytes(64 << 10).unwrap(),
            2,
            &scope,
            worth_store::physical_runtime::BlobCheckpointLimit::bounded_horizon(16).unwrap(),
            worth_store::physical_runtime::PhysicalMutationDeadline::after_milliseconds(30_000)
                .unwrap(),
        )
        .unwrap();
        let mut ingest = blobs
            .begin_ingest(declaration, placement(), 1, limits)
            .unwrap();
        ingest.push(&[0x41]).unwrap();
        ingest.push(&[0x42]).unwrap();
        let published = ingest.finish().unwrap();
        serving.close();
        (object, published)
    };
    let identity = reshape_selected_catalog_leaf(root.path());
    let inspected = crate::physical_blob_journeys::selected_media::inspect(root.path());
    let denial = inspected
        .blobs(
            &worth_store_inspect::BlobSelection::default(),
            false,
            |_| Ok(()),
        )
        .unwrap_err();
    assert_eq!(
        denial.kind(),
        worth_store_inspect::InspectionDenialKind::DamagedArtifact
    );
    assert_eq!(denial.subject(), "blob_catalog");

    let serving = serving_from_open(root.path());
    let key = worth_store::physical_runtime::PhysicalIndexPointKey::blob_catalog(
        object,
        published.generation().sequence(),
    )
    .unwrap();
    let layouts = serving.blobs().unwrap().certification_catalog().unwrap();
    let btree = layouts
        .btree(worth_store_physical_format::DurableArtifactFamilyId::BlobCatalog)
        .unwrap();
    assert!(matches!(
        btree.point(key),
        Err(worth_store::physical_runtime::PhysicalLayoutDenial::NodeFamilyMismatch)
    ));
    let target = btree
        .damaged_node_scrub_target()
        .unwrap()
        .expect("registered-family shape denial issues selected diagnostic target");
    let target_record = target.scope().btree_node_identity().unwrap().0;
    assert_eq!(target_record, identity);
    drop(layouts);
    let request = worth_store::physical_runtime::ManagedPhysicalIntegrityScrubRequest::new(
        serving.store_identity(),
        [target],
        1 << 20,
        1 << 20,
        std::time::Duration::from_secs(30),
    )
    .unwrap();
    let mut scrub = serving.start_physical_integrity_scrub(request).unwrap();
    let worth_store::physical_runtime::ManagedPhysicalIntegrityScrubProgress::WindowInspected(
        window,
    ) = scrub.next_window()
    else {
        panic!("selected malformed catalog node must be inspected")
    };
    assert_eq!(window.scope.btree_node_identity().unwrap().0, target_record);
    assert!(matches!(
        window.outcome,
        worth_store_physical_format::integrity::PhysicalIntegrityObservationOutcome::Rejected(worth_store_physical_format::integrity::PhysicalIntegrityRejection::Damaged(
            localization
        )) if localization.scope().btree_node_identity().unwrap().0 == target_record
            && localization.cause() == worth_store_physical_format::integrity::PhysicalDamageCause::MalformedStructure
            && localization.field() == Some(worth_store_physical_format::integrity::PhysicalFormatField::Payload)
    ));
    assert_eq!(window.validation_counters.inspected_frames(), 1);
    assert_eq!(window.validation_counters.rejected_frames(), 1);
    assert_eq!(window.validation_counters.intact_frames(), 0);
    assert_eq!(window.counters.completed_windows, 1);
    assert_eq!(window.counters.validated_windows, 0);
    assert_eq!(window.counters.damaged_windows, 1);
}
