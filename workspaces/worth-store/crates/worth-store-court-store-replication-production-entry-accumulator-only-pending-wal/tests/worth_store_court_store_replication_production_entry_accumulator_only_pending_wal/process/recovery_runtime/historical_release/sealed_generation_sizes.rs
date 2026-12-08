use super::*;
use worth_store::physical_runtime::{PhysicalReclaimBudget, PhysicalReclaimPassEnd};
use worth_store_test_support::harness::physical_residency::canonical_physical_batch_acknowledgment;
use worth_store_testkit_recovery_runtime::support::read_record;

const KIB: u64 = 1024;
const PAGE_BYTES: u64 = 16 * KIB;

#[test]
fn sealed_generation_repacking_covers_sparse_files_through_half_a_mebibyte() {
    for pages in [5, 12, 26, 32] {
        exercise_size(pages);
    }
}

pub(super) fn exercise_size(pages: u64) {
    let world = PhysicalResidencyStoreWorld::initialize_for_recovery_with_segment_pages(
        "sealed-generation-sizes",
        64,
    )
    .unwrap();
    let records = (0..pages)
        .map(|index| value(index as u8, HALF_PAGE_VALUE))
        .collect::<Vec<_>>();
    let acknowledgment = canonical_physical_batch_acknowledgment(
        &world,
        [45; 32],
        records.iter().map(Vec::as_slice),
    );
    let serving = world.serving();
    serving.certification_publish_committed_root();
    let directory = world.root().join("families/records/segments");
    let files = inline_generation_files(world.root());
    let original = files
        .iter()
        .find(|file| std::fs::metadata(directory.join(file)).unwrap().len() == pages * PAGE_BYTES)
        .expect("the batch built the named physical size band");

    for generation in 0..3 {
        publish(
            serving,
            world.placement(),
            name(CHECKPOINT),
            generation,
            value(42, 500),
        )
        .unwrap();
    }
    let pass = repack(serving, world.placement());
    assert!(pass.repacked_generations > 0, "{pages} pages: {pass:?}");
    assert_ne!(pass.end, PhysicalSealedPageRepackPassEnd::Refused);

    // A large displaced file has the oldest segment/generation identity.
    // It stays behind a small byte window while later files retire.
    let bounded = serving.reclaim_within_budget(PhysicalReclaimBudget::new(64, 64 * KIB));
    assert!(bounded.retired_bytes > 0, "{pages} pages: {bounded:?}");
    assert!(directory.join(original).exists());

    let root = world.retained_root();
    drop(world);
    let reopened = serve(root.path(), "sealed generation after bounded retirement");
    let settled = reopened.reclaim_within_budget(PhysicalReclaimBudget::new(64, 4 * 1024 * KIB));
    assert_eq!(
        settled.end,
        PhysicalReclaimPassEnd::Drained,
        "{pages} pages"
    );
    assert!(!directory.join(original).exists(), "{pages}-page orphan");
    assert_eq!(
        current(&reopened, name(CHECKPOINT)),
        Some((3, value(42, 500)))
    );
    for (record, expected) in acknowledgment.record_ids().zip(records) {
        assert_eq!(read_record(&reopened, record), expected);
    }
    reopened.close();
}
