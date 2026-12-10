//! Three degraded reopens of a directory home, each with its own typed
//! outcome: a tier-two reading with no memo entry recomputes only its own
//! key; a flipped byte in a required mesh chunk reads as an integrity
//! refusal, never as other bytes or a panic; and an upgraded producer
//! version settles every body afresh and persists the new digests.

use std::sync::atomic::{AtomicU64, Ordering};

use cad_slice_court::{
    expected, memoized_mass, mesh_digests, read_mesh, reconcile, settle_edit, upload, Features,
    GeometryProducer, MassReading, MassReadingV2, Slice, SliceV2, DENSITY,
};
use worth_query_host::{Home, MemoTag, ReadAccess};

use super::gates::{meshes_match_oracle, producer_ran};
use crate::{build, index, Medium, BODIES};

/// The body whose memo entry is never written.
const UNMEMOIZED: u32 = 77;
/// The body whose stored mesh chunk is flipped.
const CORRUPTED: u32 = 42;

fn oracle_mass(key: u32) -> u64 {
    let volume = expected(1, key, Features::initial(key)).unwrap().volume;
    volume.unsigned_abs() * DENSITY
}

#[test]
fn an_unmemoized_reading_recomputes_only_its_own_key_after_a_cold_reboot() {
    let medium = Medium::dir("unmemoized-reading");
    let (home, world) = build(&medium);
    let runs = AtomicU64::new(0);
    {
        let snapshot = home.session(world.cast.designer).unwrap().pin().unwrap();
        for key in (0..BODIES).filter(|key| *key != UNMEMOIZED) {
            memoized_mass::<MassReading, _>(&snapshot, key, &runs).unwrap();
        }
    }
    assert_eq!(runs.load(Ordering::SeqCst), u64::from(BODIES - 1));

    let home: Home<Slice> = medium.reboot(home);
    let (runs, producer) = (AtomicU64::new(0), GeometryProducer::new(1));
    let designer = home.session(world.cast.designer).unwrap();
    assert_eq!(reconcile(&designer, &producer, &world.placed).unwrap(), 0);
    let snapshot = designer.pin().unwrap();
    let kept = memoized_mass::<MassReading, _>(&snapshot, 5, &runs).unwrap();
    assert_eq!(
        kept,
        (oracle_mass(5), MemoTag::Reused),
        "the memo outlives the reboot"
    );
    let missing = memoized_mass::<MassReading, _>(&snapshot, UNMEMOIZED, &runs).unwrap();
    assert_eq!(missing, (oracle_mass(UNMEMOIZED), MemoTag::Produced));
    for key in 0..BODIES {
        let (mass, tag) = memoized_mass::<MassReading, _>(&snapshot, key, &runs).unwrap();
        assert_eq!(
            (mass, tag),
            (oracle_mass(key), MemoTag::Reused),
            "body {key}"
        );
    }
    assert_eq!(
        runs.load(Ordering::SeqCst),
        1,
        "only the missing key was recomputed"
    );
    producer_ran(&producer, 0).expect("no tier-one output was settled again");

    // Telemetry, not a verdict: the memo key binds the head commit, so an
    // edit of one body re-asks every other body's reading.
    let edited = world.placed[index(0)];
    let after = Features {
        boss: 9,
        ..world.features[0]
    };
    settle_edit(&designer, &producer, &edited, (world.features[0], after)).unwrap();
    let moved = designer.pin().unwrap();
    let before = runs.load(Ordering::SeqCst);
    for key in 1..BODIES {
        memoized_mass::<MassReading, _>(&moved, key, &runs).unwrap();
    }
    let rerun = runs.load(Ordering::SeqCst) - before;
    println!(
        "cad-slice memo: an edit of body 0 re-asked {rerun} of {} unaffected readings",
        BODIES - 1
    );
}

#[test]
fn a_flipped_mesh_byte_reads_as_an_integrity_refusal_after_a_cold_reboot() {
    let medium = Medium::dir("flipped-mesh-byte");
    let (home, world) = build(&medium);
    home.close().unwrap();
    drop(home);
    let oracle = expected(1, CORRUPTED, world.features[index(CORRUPTED)]).unwrap();
    medium.flip_stored_byte(&oracle.mesh);

    let home = medium.open::<Slice>();
    let producer = GeometryProducer::new(1);
    let designer = home.session(world.cast.designer).unwrap();
    assert_eq!(
        reconcile(&designer, &producer, &world.placed).unwrap(),
        0,
        "the rows are intact"
    );
    let scrub = home.storage().scrub_step(usize::MAX).unwrap();
    assert_eq!(
        scrub.corrupt_chunks.len(),
        1,
        "scrub names the flipped chunk: {scrub:?}"
    );
    let corrupted = &world.placed[index(CORRUPTED)];
    let refused = read_mesh(&designer, corrupted)
        .unwrap()
        .expect_err("never other bytes");
    println!("cad-slice integrity: body {CORRUPTED} mesh read refused: {refused}");
    assert!(
        refused.to_string().contains("content hash"),
        "an integrity refusal: {refused}"
    );
    let others: Vec<_> = world
        .placed
        .iter()
        .filter(|body| body.key != CORRUPTED)
        .copied()
        .collect();
    let shapes: Vec<_> = others
        .iter()
        .map(|body| world.features[index(body.key)])
        .collect();
    meshes_match_oracle(&designer, &others, (&shapes, 1)).unwrap();

    // Writing the producer's bytes again heals the quarantined chunk.
    upload(&designer, &oracle.mesh).unwrap();
    assert_eq!(
        read_mesh(&designer, corrupted).unwrap().unwrap(),
        oracle.mesh
    );
    producer_ran(&producer, 0).unwrap();
}

#[test]
fn an_upgraded_producer_version_settles_afresh_and_persists_its_digests() {
    let medium = Medium::dir("upgraded-producer");
    let (home, world) = build(&medium);
    let runs = AtomicU64::new(0);
    let first = home.session(world.cast.designer).unwrap().pin().unwrap();
    assert_eq!(
        memoized_mass::<MassReading, _>(&first, 5, &runs).unwrap().1,
        MemoTag::Produced
    );
    let v1 = mesh_digests(&first, &world.placed).unwrap();
    drop(first);

    let home: Home<SliceV2> = medium.reboot(home);
    let snapshot = home.session(world.cast.designer).unwrap().pin().unwrap();
    let upgraded = memoized_mass::<MassReadingV2, _>(&snapshot, 5, &runs).unwrap();
    assert_eq!(
        upgraded,
        (oracle_mass(5), MemoTag::Produced),
        "a new recipe version never reuses"
    );
    assert_eq!(
        memoized_mass::<MassReadingV2, _>(&snapshot, 5, &runs)
            .unwrap()
            .1,
        MemoTag::Reused
    );
    drop(snapshot);

    let home: Home<Slice> = medium.reboot(home);
    let producer = GeometryProducer::new(2);
    let designer = home.session(world.cast.designer).unwrap();
    assert_eq!(reconcile(&designer, &producer, &world.placed).unwrap(), 200);
    producer_ran(&producer, u64::from(BODIES)).unwrap();
    let v2 = mesh_digests(&designer, &world.placed).unwrap();
    assert!(
        v1.iter().zip(&v2).all(|(old, new)| old != new),
        "every digest moved"
    );
    meshes_match_oracle(&designer, &world.placed, (&world.features, 2)).unwrap();
    drop(designer);

    let home: Home<Slice> = medium.reboot(home);
    let producer = GeometryProducer::new(2);
    let designer = home.session(world.cast.designer).unwrap();
    assert_eq!(reconcile(&designer, &producer, &world.placed).unwrap(), 0);
    producer_ran(&producer, 0).expect("the upgrade persisted");
    assert_eq!(mesh_digests(&designer, &world.placed).unwrap(), v2);
    meshes_match_oracle(&designer, &world.placed, (&world.features, 2)).unwrap();
}
