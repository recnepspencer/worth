//! Released records, sealed-page repacking and arena evacuation leave the
//! store writable and recoverable: a released inline tail, an empty sealed
//! generation beside a released tail-page slot, a repack interrupted by a
//! crash, and a copy an evacuation pass abandoned or a crash left behind.

pub(crate) use std::path::{Path, PathBuf};
pub(crate) use worth_store::physical_runtime::{
    certification::CertificationPhysicalMutationCheckpoint, AdmittedRecordPlacementPolicy,
    PhysicalArenaEvacuationPass, PhysicalArenaEvacuationPassEnd, PhysicalSealedPageRepackPass,
    PhysicalSealedPageRepackPassEnd, ServingPhysicalRuntime,
};
pub(crate) use worth_store_test_support::harness::physical_residency::PhysicalResidencyStoreWorld;
pub(crate) use worth_store_testkit_recovery_runtime::production_entry::anchored_records::{
    assert_journal, current, name, publish, publish_journal_entry, value, CHECKPOINT,
};
pub(crate) use worth_store_testkit_recovery_runtime::production_entry::ordered_journals::canonical_journal_oracle::{
    placement, serve,
};

pub(crate) const REPACK_CHILD: &str =
    "process::recovery_runtime::historical_release::repack_parks_at_seam_child";
pub(crate) const MARKER: &str = "HISTORICAL_RELEASE_MARKER";
pub(crate) const SEAM: &str = "HISTORICAL_RELEASE_SEAM";

/// An inline anchored value under the 8 KiB extent threshold of a 16 KiB
/// page, large enough that two of them never share a page.
pub(crate) const HALF_PAGE_VALUE: usize = 7_800;
/// An anchored value stored as an extent.
pub(crate) const EXTENT_VALUE: usize = 60_000;

/// Runs `operation` under a fresh serial request with no ceiling.
pub(crate) fn with_request<R>(
    operation: impl FnOnce(&worth_execution::ExecutionRequest<'_, '_>) -> R,
) -> R {
    let cancellation = worth_execution::CancellationSource::new();
    let request = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(None),
        cancellation.token(),
        None,
    );
    operation(&worth_execution::ExecutionRequest::serial(&request))
}

pub(crate) fn repack(
    serving: &ServingPhysicalRuntime,
    placement: AdmittedRecordPlacementPolicy,
) -> PhysicalSealedPageRepackPass {
    with_request(|execution| {
        serving
            .repack_sealed_pages_within_request(execution, placement, 4)
            .unwrap_or_else(|(pass, stop)| panic!("repack stopped: {pass:?} {stop:?}"))
    })
}

pub(crate) fn evacuate(
    serving: &ServingPhysicalRuntime,
    placement: AdmittedRecordPlacementPolicy,
) -> PhysicalArenaEvacuationPass {
    evacuate_moves(serving, placement, 4)
}

pub(crate) fn evacuate_moves(
    serving: &ServingPhysicalRuntime,
    placement: AdmittedRecordPlacementPolicy,
    max_moves: u64,
) -> PhysicalArenaEvacuationPass {
    with_request(|execution| {
        serving
            .evacuate_arenas_within_request(execution, placement, max_moves)
            .unwrap_or_else(|(pass, stop)| panic!("evacuation stopped: {pass:?} {stop:?}"))
    })
}

/// Three values of one anchor. The first two each fill their own page, and
/// the second releases the first, leaving its sealed generation with nothing
/// live. The third appends onto the tail page and releases the second, which
/// stays on that page as a slot no route names. Returns the third value.
pub(crate) fn empty_generation_beside_released_tail_slot(
    serving: &ServingPhysicalRuntime,
    placement: AdmittedRecordPlacementPolicy,
) -> Vec<u8> {
    let anchor = name(CHECKPOINT);
    publish(serving, placement, anchor, 0, value(1, HALF_PAGE_VALUE)).expect("first value");
    publish(serving, placement, anchor, 1, value(2, HALF_PAGE_VALUE))
        .expect("the second value releases the first");
    let third = value(3, 500);
    publish(serving, placement, anchor, 2, third.clone())
        .expect("the third value appends onto the tail page and releases the second");
    third
}

/// Recovery after a repack crash: the value and journal read, the store
/// takes inline writes and further repacks, and a second recovery agrees.
pub(crate) fn assert_recovers_after_repack_crash(root: &Path, payload: &[u8], stage: &str) {
    let serving = serve(root, stage);
    assert_eq!(
        current(&serving, name(CHECKPOINT)),
        Some((3, payload.to_vec()))
    );
    publish_journal_entry(&serving, placement(), 1);
    let pass = repack(&serving, placement());
    assert_ne!(
        pass.end,
        PhysicalSealedPageRepackPassEnd::Refused,
        "{stage}: {pass:?}"
    );
    let fourth = value(4, 700);
    publish(&serving, placement(), name(CHECKPOINT), 3, fourth.clone())
        .expect("an inline value after recovery");
    serving.close();
    let again = serve(root, &format!("{stage} second recovery"));
    assert_eq!(current(&again, name(CHECKPOINT)), Some((4, fourth)));
    assert_journal(&again, 1);
    again.close();
}

/// Starts the repack child, waits until it parks at `seam`, kills it and
/// returns the store root and the payload it last published.
pub(crate) fn kill_repack_at(marker: &Path, seam: &str) -> (PathBuf, Vec<u8>) {
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", REPACK_CHILD, "--ignored", "--nocapture"])
        .env(MARKER, marker)
        .env(SEAM, seam)
        .env("TMP", marker)
        .env("TEMP", marker)
        .env("TMPDIR", marker)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("launch the repack child");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    while !marker.join("reached").exists() {
        if child.try_wait().unwrap().is_some() || std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let output = child.wait_with_output().unwrap();
            panic!(
                "the repack child did not reach {seam}: {} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    let root = PathBuf::from(std::fs::read_to_string(marker.join("root-path.txt")).unwrap());
    let payload = std::fs::read(marker.join("payload.bin")).unwrap();
    (root, payload)
}

pub(crate) fn repack_seam(label: &str) -> CertificationPhysicalMutationCheckpoint {
    match label {
        "after-wal" => CertificationPhysicalMutationCheckpoint::AfterWalDurability,
        "after-replace" => CertificationPhysicalMutationCheckpoint::AfterRootReplacement,
        other => panic!("unknown repack seam {other}"),
    }
}
