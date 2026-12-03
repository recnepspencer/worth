//! A bundle frames its successors on the heads the previous bundle of the
//! same runtime committed, each ending in an entry chained inside its batch;
//! every jump pointer still names exactly the record media holds, before and
//! after recovery.
use super::*;

#[test]
fn a_bundle_framed_on_a_chained_bundle_head_keeps_every_jump_pointer() {
    let world = PhysicalResidencyStoreWorld::initialize_for_recovery("journal-bundle-chained")
        .expect("journal store");
    let serving = world.serving();
    for round in 0..4 {
        let staged = [
            (commits(), 2 * round + 1),
            (transitions(), 3 * round + 1),
            (commits(), 2 * round + 2),
            (transitions(), 3 * round + 2),
            (ledger(), round + 1),
            (transitions(), 3 * round + 3),
        ];
        bundle(serving, world.placement(), &staged)
            .publish_after_writer()
            .unwrap_or_else(|failure| panic!("round {round}: {failure:?}"));
    }
    assert_holds(serving, commits(), 8);
    assert_holds(serving, transitions(), 12);
    assert_holds(serving, ledger(), 4);

    let retained = world.retained_root();
    drop(world);
    let recovered = serve(retained.path(), "chained bundle runtime");
    assert_holds(&recovered, commits(), 8);
    assert_holds(&recovered, transitions(), 12);
    assert_holds(&recovered, ledger(), 4);
    let _ = recovered.close();
}
