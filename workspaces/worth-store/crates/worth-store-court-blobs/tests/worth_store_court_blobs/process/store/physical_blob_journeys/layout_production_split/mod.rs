use {
    worth_store_testkit_store::fixture::admitted_blob_scope,
    worth_store_testkit_store::fixture::configuration,
    worth_store_testkit_store::fixture::serving_from_initialization_with_placement,
    worth_store_testkit_store::fixture::serving_from_open,
};

#[test]
fn production_catalog_split_answers_point_range_prefix_from_selected_pages() {
    let root = tempfile::tempdir().unwrap();
    let (format, _, _) = configuration();
    // An admitted low fill exercises real COW splits without 260 heavyweight
    // blob publications. It is not a fixed-topology certification tree.
    let placement = worth_store::physical_runtime::PhysicalRecordPlacementPolicy::builder()
        .page_fill(worth_store::physical_runtime::PageFillPercent::new(10).unwrap())
        .admit(format)
        .unwrap();
    let serving = serving_from_initialization_with_placement(root.path(), placement);
    let scope = admitted_blob_scope("c11.layout.production-split");
    let limits = worth_store::physical_runtime::BlobReadLimits::new(
        std::num::NonZeroU64::new(4096).unwrap(),
    );
    let mut model = Vec::new();
    for ordinal in 0..30_u8 {
        let blobs = serving.blobs().unwrap();
        let object = blobs.issue_object_id(limits).unwrap();
        let declaration = worth_store::physical_runtime::BlobIngestDeclaration::new(
            object,
            worth_store::physical_runtime::BlobChunkSize::from_bytes(64 * 1024).unwrap(),
            2,
            &scope,
            worth_store::physical_runtime::BlobCheckpointLimit::bounded_horizon(16).unwrap(),
            worth_store::physical_runtime::PhysicalMutationDeadline::after_milliseconds(30_000)
                .unwrap(),
        )
        .unwrap();
        let mut ingest = blobs
            .begin_ingest(declaration, placement, 1, limits)
            .unwrap();
        ingest.push(&[ordinal]).unwrap();
        ingest.push(&[ordinal ^ 0x5A]).unwrap();
        let published = ingest.finish().unwrap();
        let marker = serving
            .certification_selected_latest_blob_publication()
            .unwrap()
            .unwrap();
        model.push((
            worth_store::physical_runtime::PhysicalIndexPointKey::blob_catalog(
                object,
                published.generation().sequence(),
            )
            .unwrap(),
            object,
            marker.record(),
        ));
    }
    model.sort_by_key(|(key, _, _)| key.canonical_bytes());
    serving.close();

    let reopened = serving_from_open(root.path());
    let layouts = reopened.blobs().unwrap().certification_catalog().unwrap();
    let catalog = layouts
        .btree(worth_store_physical_format::DurableArtifactFamilyId::BlobCatalog)
        .unwrap();
    let ordinary = catalog.point(model[0].0).unwrap();
    for (key, _, record) in &model {
        let point = catalog.point(*key).unwrap();
        assert_eq!(point.selected_record(), Some(*record));
        assert_eq!(
            point.counters().page_touches(),
            point.counters().node_decodes()
        );
        assert_eq!(
            point.counters().page_touches(),
            2,
            "production insertion split the root"
        );
    }
    catalog.certification_inject_extra_protected_page_read();
    let injected = catalog.point(model[0].0).unwrap();
    assert_eq!(injected.selected_record(), ordinary.selected_record());
    assert_eq!(
        injected.counters().node_decodes(),
        ordinary.counters().node_decodes()
    );
    assert_eq!(
        injected.counters().page_touches(),
        ordinary.counters().page_touches() + 1
    );
    let mut short = catalog
        .range(
            worth_store::physical_runtime::PhysicalIndexRange::from(model[0].0),
            worth_store::physical_runtime::PhysicalIndexScanBudget::pages(2).unwrap(),
        )
        .unwrap();
    assert!(short.by_ref().any(|entry| matches!(
        entry,
        Err(worth_store::physical_runtime::PhysicalLayoutDenial::ScanBudgetExhausted)
    )));
    let full = catalog
        .range(
            worth_store::physical_runtime::PhysicalIndexRange::from(model[0].0),
            worth_store::physical_runtime::PhysicalIndexScanBudget::pages(64).unwrap(),
        )
        .unwrap();
    let observed = full
        .map(Result::unwrap)
        .map(|entry| (entry.canonical_key(), entry.selected_record()))
        .collect::<Vec<_>>();
    let expected = model
        .iter()
        .map(|(key, _, record)| (key.canonical_bytes(), *record))
        .collect::<Vec<_>>();
    assert_eq!(observed, expected);
    let prefix = catalog
        .prefix(
            worth_store::physical_runtime::PhysicalIndexPrefix::blob_object(model[15].1),
            worth_store::physical_runtime::PhysicalIndexScanBudget::pages(64).unwrap(),
        )
        .unwrap()
        .map(Result::unwrap)
        .collect::<Vec<_>>();
    assert_eq!(prefix.len(), 1);
    assert_eq!(prefix[0].selected_record(), model[15].2);
    drop(short);
    drop(layouts);
    reopened.close();

    use crate::physical_blob_journeys::selected_media::{
        inspect, selected_catalog, selected_record,
    };

    let inspection = inspect(root.path());
    let catalog = selected_record(&inspection, selected_catalog(&inspection));
    let node = worth_store_physical_format::BTreeNodeV1::decode(&catalog.bytes).unwrap();
    let expected = u64::from(node.level()) + 1;
    assert_eq!(ordinary.counters().page_touches(), expected);
    assert_eq!(injected.counters().page_touches(), expected + 1);
    let summary = inspection
        .blobs(
            &worth_store_inspect::BlobSelection::default(),
            false,
            |_| Ok(()),
        )
        .unwrap();
    assert_eq!(summary.matched_generations, model.len() as u64);
}
