//! The coverage and scan-reuse rules, on the vectors
//! `specs/lean/sealed_repack_bounds` replays (`vector_*`).

use worth_store_physical_format::DurablePhysicalRootManifest;

use super::super::sealed_page_scan::SealedGenerationScan;
use super::{RecoveryHorizon, SealedRepackProgress, SealedRepackSource};
use crate::physical_runtime::SealedGeneration;

const TARGET: SealedGeneration = SealedGeneration {
    segment: 3,
    generation: 7,
};

fn root(generation: u64, tree_identity: u64) -> DurablePhysicalRootManifest {
    DurablePhysicalRootManifest::builder(generation, tree_identity, 2, 1)
        .admit()
        .unwrap()
}

fn scan_with_newest_page_lsn(newest_page_lsn: u64) -> SealedGenerationScan {
    SealedGenerationScan {
        pages: Vec::new(),
        live: Vec::new(),
        live_bytes: 0,
        file_bytes: 16 * 1024,
        newest_page_lsn,
    }
}

#[test]
fn a_horizon_covers_only_page_lsns_strictly_below_its_exclusive_end() {
    assert!(RecoveryHorizon(5).covers(4));
    // A member at the cutoff is replayed by recovery from that cutoff.
    assert!(!RecoveryHorizon(5).covers(5));
    // No completed checkpoint covers nothing, not even a genesis page.
    assert!(!RecoveryHorizon(0).covers(0));
}

#[test]
fn coverage_is_judged_on_the_newest_page_lsn_the_scan_read() {
    let source = SealedRepackSource::read(TARGET, &root(4, 1), scan_with_newest_page_lsn(9));
    assert!(!source.covered_by(RecoveryHorizon(9)));
    assert!(source.covered_by(RecoveryHorizon(10)));
}

#[test]
fn a_late_older_checkpoint_never_lowers_the_retained_horizon() {
    let progress = SealedRepackProgress::default();
    assert_eq!(progress.horizon(), RecoveryHorizon(0));
    progress.advance(10);
    progress.advance(7);
    assert_eq!(progress.horizon(), RecoveryHorizon(10));
    progress.advance(12);
    assert_eq!(progress.horizon(), RecoveryHorizon(12));
}

#[test]
fn a_scan_stands_in_only_under_the_root_basis_it_was_read_under() {
    let source = SealedRepackSource::read(TARGET, &root(4, 1), scan_with_newest_page_lsn(1));
    assert!(source.read_under(&root(4, 1)));
    assert!(!source.read_under(&root(5, 1)), "a newer root re-scans");
    assert!(
        !source.read_under(&root(4, 2)),
        "another tree's root of the same generation re-scans"
    );
    assert_eq!(source.root_generation(), 4);
    assert_eq!(source.target(), TARGET);
}
