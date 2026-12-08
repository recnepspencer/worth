use super::super::*;
use std::collections::BTreeSet;
use std::ffi::OsString;
use worth_proof::TransitionOutcome;
use worth_store::physical_runtime::{
    PhysicalCheckpointDeadline, PhysicalCheckpointIdempotencyKey, PhysicalCheckpointOutcome,
    PhysicalCheckpointRequest, PhysicalReclaimBudget, PhysicalReclaimPassEnd,
};
use worth_store_physical_format::{
    DurablePhysicalRootManifest, PhysicalSegmentMembershipBlock, RecordArtifactFile,
};
use worth_store_test_support::harness::physical_residency::canonical_physical_mutation_acknowledgment;

#[test]
fn sustained_supersession_retires_every_unpinned_directory_generation_without_reopen() {
    const COMMITS: u64 = 1_200;
    let world = PhysicalResidencyStoreWorld::initialize_for_recovery_with_inline_layout(
        "sustained-inline-retirement",
        64,
        16,
    )
    .expect("store");
    let serving = world.serving();
    for generation in 0..COMMITS {
        let mut key = [0x47; 32];
        key[..8].copy_from_slice(&generation.to_le_bytes());
        let _ =
            canonical_physical_mutation_acknowledgment(&world, key, &value(generation as u8, 72));
        serving.certification_publish_committed_root();
        if generation % 64 == 63 {
            checkpoint(serving, generation);
        }
    }
    let live = selected_generations(world.root(), COMMITS + 1);
    let before = inline_generation_files(world.root());
    assert!(live.is_subset(&before));
    let orphans = (before.len() - live.len()) as u64;
    assert!(
        orphans > 1_000,
        "observed {orphans} superseded files before reclaim"
    );

    let mut reclaimed = 0;
    for _ in 0..COMMITS.div_ceil(64) * 2 {
        let pass = serving.reclaim_within_budget(PhysicalReclaimBudget::new(64, 8 << 20));
        reclaimed += pass.retired_artifacts;
        match pass.end {
            PhysicalReclaimPassEnd::Drained => break,
            PhysicalReclaimPassEnd::BudgetExhausted => {}
            denial => panic!("retirement refused: {denial:?}"),
        }
    }
    assert_eq!(inline_generation_files(world.root()), live);
    assert_eq!(reclaimed, orphans);
    world.close();
}

fn checkpoint(serving: &ServingPhysicalRuntime, generation: u64) {
    let mut key = [0x73; 32];
    key[..8].copy_from_slice(&generation.to_le_bytes());
    let request = PhysicalCheckpointRequest::fuzzy(
        PhysicalCheckpointIdempotencyKey::new(key),
        PhysicalCheckpointDeadline::after_milliseconds(30_000).unwrap(),
    );
    let TransitionOutcome::Success(handle) = serving.checkpoints().start(request).into_raw() else {
        panic!("checkpoint admission failed at generation {generation}");
    };
    assert!(matches!(
        handle.wait(),
        PhysicalCheckpointOutcome::Completed(_)
    ));
}

fn selected_generations(root: &Path, generation: u64) -> BTreeSet<OsString> {
    use crate::artifact_snapshot::process_context::record_artifact_path;
    let manifest = record_artifact_path(root, RecordArtifactFile::RootManifest { generation });
    let (manifest, _) =
        DurablePhysicalRootManifest::decode(&std::fs::read(manifest).unwrap(), u16::MAX).unwrap();
    let mut files = BTreeSet::new();
    let mut pending = manifest.segment_root().into_iter().collect::<Vec<_>>();
    while let Some(reference) = pending.pop() {
        let path = record_artifact_path(
            root,
            RecordArtifactFile::SegmentMembershipBlock {
                generation: reference.generation(),
                block: reference.block(),
            },
        );
        let (block, _) = PhysicalSegmentMembershipBlock::decode(
            &std::fs::read(path).unwrap(),
            manifest.node_capacity(),
        )
        .unwrap();
        match block {
            PhysicalSegmentMembershipBlock::Leaf { entries, .. } => {
                files.extend(entries.into_iter().map(|entry| {
                    OsString::from(
                        RecordArtifactFile::Segment {
                            segment: entry.page_cell().segment_id().get(),
                            generation: entry.data_generation(),
                        }
                        .file_name(),
                    )
                }))
            }
            PhysicalSegmentMembershipBlock::Branch { children, .. } => pending.extend(children),
        }
    }
    files
}
