//! An evacuation copy an earlier pass left live, or that a crash left
//! recovered, never wedges arena evacuation: the next pass resumes the live
//! copy, or settles the recovered one (cancel, resolved by covering
//! checkpoints) before it starts another.

#[allow(unused_imports)]
use crate::historical_release::*;
use worth_store::physical_runtime::{
    PhysicalExtentCopyPhase, PhysicalExtentCopyProgress, PhysicalMutationIdempotencyMaterial,
};
use worth_store_testkit_recovery_runtime::support::{
    append, configuration, initialize, open, scan, EXTENT_BYTES,
};

const COPY_CHILD: &str = "process::recovery_runtime::historical_release::evacuation_residue::second_copy_parks_mid_copy_child";

fn source_payload_count(serving: &ServingPhysicalRuntime, byte: u8) -> usize {
    scan(serving)
        .iter()
        .filter(|(_, bytes)| {
            bytes.len() == EXTENT_BYTES && bytes.iter().all(|value| *value == byte)
        })
        .count()
}

/// Begins the certification copy of `source` and advances it until it has
/// copied some payload under its durable intent.
fn begin_partial_copy(
    serving: &ServingPhysicalRuntime,
    source: worth_store_physical_format::PersistedRecordIdentity,
    material: [u8; 32],
) -> PhysicalExtentCopyProgress {
    let (_, placement, _) = configuration();
    let submission = serving.record_submission();
    let key = submission
        .issue_idempotency_key(PhysicalMutationIdempotencyMaterial::new(material))
        .unwrap();
    let request = worth_store::physical_runtime::PhysicalMutationRequest::platform_durable(
        key,
        worth_store::physical_runtime::PhysicalMutationDeadline::after_milliseconds(30_000)
            .unwrap(),
    );
    let Ok(mut progress) = submission
        .certification_begin_selected_extent_copy(placement, request, source)
        .unwrap()
    else {
        panic!("the selected extent copy did not admit")
    };
    for _ in 0..128 {
        if progress.phase == PhysicalExtentCopyPhase::Copying
            && progress.completed_payload_bytes > 0
        {
            break;
        }
        progress = submission.advance_extent_copy().unwrap();
    }
    assert_eq!(progress.phase, PhysicalExtentCopyPhase::Copying);
    progress
}

/// A copy an earlier pass left live (the caller stopped it mid-copy) is
/// resumed and published by the next pass, not left to wedge evacuation.
#[test]
fn an_evacuation_pass_resumes_a_copy_an_earlier_pass_left_live() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("store");
    let serving = initialize(&root);
    let (_, placement, _) = configuration();
    append(&serving, placement, [221; 32], b"seed");
    let source =
        append(&serving, placement, [222; 32], &vec![83; EXTENT_BYTES]).persisted_records()[0];
    crate::c11_arena_copy_crash::checkpoint_source(&serving);
    begin_partial_copy(&serving, source, [223; 32]);
    let pass = evacuate(&serving, placement);
    assert!(
        pass.moved_extents >= 1,
        "the next pass moves the extent: {pass:?}"
    );
    assert_ne!(
        pass.end,
        PhysicalArenaEvacuationPassEnd::Refused,
        "{pass:?}"
    );
    assert_eq!(
        source_payload_count(&serving, 83),
        1,
        "the moved extent reads once"
    );
    serving.close();
    let reopened = open(&root);
    assert_eq!(source_payload_count(&reopened, 83), 1);
    reopened.close();
}

/// A process killed mid-copy reopens with the copy obligation recovered
/// from the WAL; its destination is staged in a published arena. The first
/// evacuation pass settles it: the private destination claim is released,
/// the payload stays exact and the store reopens again cleanly.
#[test]
fn an_evacuation_pass_after_a_crash_mid_copy_settles_the_recovered_obligation() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("store");
    let destination = kill_second_copy(directory.path());
    drop(crate::c11_arena_copy_crash::recover(&root));
    let serving = open(&root);
    let holds = |serving: &ServingPhysicalRuntime| {
        serving.certification_holds_recovered_copy_destination(
            destination[0],
            destination[1],
            destination[2],
        )
    };
    assert!(holds(&serving), "reopen recovers the copy obligation");
    let (_, placement, _) = configuration();
    let pass = evacuate(&serving, placement);
    assert_ne!(
        pass.end,
        PhysicalArenaEvacuationPassEnd::Refused,
        "{pass:?}"
    );
    assert!(!holds(&serving), "the pass settles the recovered copy");
    assert_eq!(
        source_payload_count(&serving, 71),
        1,
        "the source stays exact"
    );
    append(&serving, placement, [224; 32], &vec![52; EXTENT_BYTES]);
    serving.close();
    let reopened = open(&root);
    assert!(!holds(&reopened), "the settled copy stays settled");
    assert_eq!(source_payload_count(&reopened, 71), 1);
    assert_eq!(source_payload_count(&reopened, 52), 1);
    reopened.close();
}

/// Runs the child to its mid-copy seam, kills it and returns the recovered
/// copy's destination `[arena, offset, length]`.
fn kill_second_copy(directory: &Path) -> [u64; 3] {
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", COPY_CHILD, "--ignored", "--nocapture"])
        .env(MARKER, directory)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    while !directory.join("reached").exists() {
        if child.try_wait().unwrap().is_some() || std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let output = child.wait_with_output().unwrap();
            panic!(
                "the copy child did not reach its seam: {} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    let intents =
        crate::pre_final::independent_copy_intent::produced_copy_intents(&directory.join("store"));
    let last = intents.last().expect("the second copy's durable intent");
    assert!(
        last.destination[0] < 3,
        "the second copy stages in a published arena: {:?}",
        last.destination
    );
    last.destination
}

#[test]
#[ignore = "parent kills this process mid-way through a copy into a published arena"]
fn second_copy_parks_mid_copy_child() {
    let directory = PathBuf::from(std::env::var_os(MARKER).unwrap());
    let root = directory.join("store");
    let (_, placement, _) = configuration();
    let source = {
        let serving = initialize(&root);
        let source =
            append(&serving, placement, [225; 32], &vec![71; EXTENT_BYTES]).persisted_records()[0];
        // A second extent keeps the first arena live once the source leaves.
        append(&serving, placement, [228; 32], &vec![44; EXTENT_BYTES]);
        crate::c11_arena_copy_crash::checkpoint_source(&serving);
        // A first copy moves the extent into a second arena and publishes it.
        begin_partial_copy(&serving, source, [226; 32]);
        let pass = evacuate_moves(&serving, placement, 1);
        assert_eq!(pass.moved_extents, 1, "the first copy publishes: {pass:?}");
        serving.close();
        source
    };
    let serving = open(&root);
    crate::c11_arena_copy_crash::checkpoint_source(&serving);
    // The second copy moves it back into the first, published arena.
    begin_partial_copy(&serving, source, [227; 32]);
    std::fs::write(directory.join("reached"), b"second-copy-mid-way").unwrap();
    loop {
        std::thread::park();
    }
}
