#[allow(unused_imports)]
use crate::historical_release::*;

#[path = "evacuation_residue/mod.rs"]
pub(crate) mod evacuation_residue;
mod extent_churn;

/// The inline value that is the root's inline tail is replaced by an
/// extent-backed one, which releases it and places nothing inline. Inline
/// writes, a crash and two recoveries all succeed.
#[test]
fn a_released_inline_tail_leaves_the_store_writable_across_a_crash() {
    let world = PhysicalResidencyStoreWorld::initialize_for_recovery("released-inline-tail")
        .expect("store");
    let serving = world.serving();
    let anchor = name(CHECKPOINT);
    publish_journal_entry(serving, world.placement(), 1);
    publish(serving, world.placement(), anchor, 0, value(1, 500))
        .expect("the inline value becomes the inline tail");
    let replacement = value(2, EXTENT_VALUE);
    publish(serving, world.placement(), anchor, 1, replacement.clone())
        .expect("an extent-backed replacement releases the inline tail");
    publish_journal_entry(serving, world.placement(), 2);
    assert_journal(serving, 2);
    let root = world.retained_root();
    // Crash: the replacement's root step is after the last Store checkpoint.
    drop(world);
    let recovered = serve(root.path(), "released inline tail");
    assert_eq!(current(&recovered, anchor), Some((2, replacement)));
    publish_journal_entry(&recovered, placement(), 3);
    let inline = value(3, 900);
    publish(&recovered, placement(), anchor, 2, inline.clone())
        .expect("an inline value after recovery");
    recovered.close();
    let again = serve(root.path(), "released inline tail second recovery");
    assert_eq!(current(&again, anchor), Some((3, inline)));
    assert_journal(&again, 3);
    publish_journal_entry(&again, placement(), 4);
    again.close();
}

/// A sealed generation with nothing live is repacked while the tail page
/// holds a slot an anchored replacement released. The repack publishes
/// membership removals and leaves the tail file untouched.
#[test]
fn an_empty_sealed_generation_repacks_beside_a_released_tail_page_slot() {
    let world = PhysicalResidencyStoreWorld::initialize_for_recovery("empty-generation-repack")
        .expect("store");
    let serving = world.serving();
    let payload = empty_generation_beside_released_tail_slot(serving, world.placement());
    let before = inline_generation_files(world.root());
    let pass = repack(serving, world.placement());
    assert!(
        pass.repacked_generations >= 1 && pass.end != PhysicalSealedPageRepackPassEnd::Refused,
        "the empty generation repacks: {pass:?}"
    );
    assert_eq!(inline_generation_files(world.root()), before);
    let next = repack(serving, world.placement());
    assert_eq!(
        (next.repacked_generations, next.end),
        (0, PhysicalSealedPageRepackPassEnd::Idle),
        "a repack leaves no empty generation behind"
    );
    assert_eq!(
        current(serving, name(CHECKPOINT)),
        Some((3, payload.clone()))
    );
    publish_journal_entry(serving, world.placement(), 1);
    let root = world.retained_root();
    drop(world);
    let recovered = serve(root.path(), "empty generation repack");
    assert_eq!(current(&recovered, name(CHECKPOINT)), Some((3, payload)));
    assert_journal(&recovered, 1);
    publish_journal_entry(&recovered, placement(), 2);
    recovered.close();
}

fn inline_generation_files(root: &Path) -> std::collections::BTreeSet<std::ffi::OsString> {
    std::fs::read_dir(root.join("families/records/segments"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect()
}

/// Killed after the repack member's WAL append, before its root: recovery
/// replays the page removals the member's canonical projection carries.
#[test]
fn a_repack_killed_after_its_wal_append_recovers_its_page_removals() {
    let marker = tempfile::tempdir().unwrap();
    let (root, payload) = kill_repack_at(marker.path(), "after-wal");
    assert_recovers_after_repack_crash(&root, &payload, "repack killed after WAL");
}

/// Killed after the repack's root replaced the current one, before any
/// later Store checkpoint: the ordered root history verifies its removals.
#[test]
fn a_repack_killed_after_its_root_replacement_recovers_through_the_ordered_history() {
    let marker = tempfile::tempdir().unwrap();
    let (root, payload) = kill_repack_at(marker.path(), "after-replace");
    assert_recovers_after_repack_crash(&root, &payload, "repack killed after root replacement");
}

#[test]
#[ignore = "parent kills this process while its repack is parked at a mutation seam"]
fn repack_parks_at_seam_child() {
    let marker = PathBuf::from(std::env::var_os(MARKER).unwrap());
    let seam = repack_seam(&std::env::var(SEAM).unwrap());
    let world =
        PhysicalResidencyStoreWorld::initialize_for_recovery("repack-crash").expect("store");
    std::fs::write(
        marker.join("root-path.txt"),
        world.root().to_string_lossy().as_bytes(),
    )
    .unwrap();
    let placement = world.placement();
    let payload = empty_generation_beside_released_tail_slot(world.serving(), placement);
    std::fs::write(marker.join("payload.bin"), &payload).unwrap();
    let (gate_sender, gate) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let serving = world.serving();
        gate_sender
            .send(serving.certification_pause_physical_mutation_at(seam))
            .unwrap();
        let _ = repack(serving, placement);
        std::mem::forget(world);
    });
    let gate = gate.recv().unwrap();
    assert!(gate.await_arrival(), "the repack did not reach its seam");
    std::fs::write(marker.join("reached"), b"repack-parked").unwrap();
    std::mem::forget(gate);
    loop {
        std::thread::park();
    }
}

mod sealed_generation_sizes;

mod inline_retirement;
