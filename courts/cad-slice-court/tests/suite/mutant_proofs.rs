//! Mutants of the slice, each caught by the verdict that guards it, so no
//! gate is tautological: a redundant producer callback after a healthy
//! reboot, a flipped stored mesh byte, and an unaffected body rewritten
//! beside the one edit.

use cad_slice_court::{
    expected, mesh_digests, reconcile, settle_edit, Features, GeometryProducer, Slice,
};
use worth_query_host::Home;

use super::gates::{meshes_match_oracle, producer_ran, unaffected_digests_kept};
use super::lifecycle::EDITED;
use crate::{build, index, Medium};

#[test]
fn a_redundant_producer_callback_fails_the_healthy_reopen_gate() {
    let medium = Medium::ram();
    let (home, world) = build(&medium);
    let home: Home<Slice> = medium.reboot(home);
    let producer = GeometryProducer::new(1);
    let designer = home.session(world.cast.designer).unwrap();
    assert_eq!(reconcile(&designer, &producer, &world.placed).unwrap(), 0);
    producer_ran(&producer, 0).expect("the unmutated reopen is healthy");
    let before = mesh_digests(&designer, &world.placed).unwrap();

    // The mutant settles an unaffected body again with unchanged features.
    let unchanged = world.features[5];
    settle_edit(
        &designer,
        &producer,
        &world.placed[5],
        (unchanged, unchanged),
    )
    .unwrap();
    let after = mesh_digests(&designer, &world.placed).unwrap();
    assert!(
        unaffected_digests_kept(&before, &after, &[]).is_ok(),
        "content addressing hides a redundant run from the digest gate"
    );
    let caught = producer_ran(&producer, 0).expect_err("the callback gate catches it");
    assert!(caught.contains("ran 1 times"), "{caught}");
}

#[test]
fn a_flipped_stored_mesh_byte_fails_the_oracle_gate() {
    let medium = Medium::dir("mutant-flipped-mesh");
    let (home, world) = build(&medium);
    let designer = home.session(world.cast.designer).unwrap();
    meshes_match_oracle(&designer, &world.placed, (&world.features, 1))
        .expect("the unmutated meshes match the oracle");
    drop(designer);
    home.close().unwrap();
    drop(home);

    let edited = expected(1, EDITED, world.features[index(EDITED)]);
    medium.flip_stored_byte(&edited.unwrap().mesh);
    let home = medium.open::<Slice>();
    let designer = home.session(world.cast.designer).unwrap();
    let caught = meshes_match_oracle(&designer, &world.placed, (&world.features, 1))
        .expect_err("the oracle gate catches the flipped byte");
    assert!(
        caught.starts_with(&format!("{EDITED}: read refused")),
        "{caught}"
    );
}

#[test]
fn a_rewritten_unaffected_body_fails_the_digest_gate() {
    let medium = Medium::ram();
    let (home, world) = build(&medium);
    let designer = home.session(world.cast.designer).unwrap();
    let before = mesh_digests(&designer, &world.placed).unwrap();
    let producer = GeometryProducer::new(1);
    let edited = world.features[index(EDITED)];
    let raised = Features { boss: 30, ..edited };
    settle_edit(
        &designer,
        &producer,
        &world.placed[index(EDITED)],
        (edited, raised),
    )
    .unwrap();
    let honest = mesh_digests(&designer, &world.placed).unwrap();
    unaffected_digests_kept(&before, &honest, &[index(EDITED)]).expect("one edit moves one digest");

    // The mutant rewrites a neighbour's mesh under another producer version.
    let neighbour = EDITED + 1;
    let shape = world.features[index(neighbour)];
    let rogue = GeometryProducer::new(2);
    settle_edit(
        &designer,
        &rogue,
        &world.placed[index(neighbour)],
        (shape, shape),
    )
    .unwrap();
    let mutated = mesh_digests(&designer, &world.placed).unwrap();
    let caught = unaffected_digests_kept(&before, &mutated, &[index(EDITED)])
        .expect_err("the digest gate catches the rewritten neighbour");
    assert!(caught.contains(&format!("[{neighbour}]")), "{caught}");
}
