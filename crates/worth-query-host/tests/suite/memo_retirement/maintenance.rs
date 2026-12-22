//! The home's own worker retires memos and reclaims their blobs in one
//! maintenance turn, with no operator asking.

use std::time::Duration;

use super::blobs::{reclaim, sized};
use super::*;
use crate::suite::fixture::{clock, config_at};

#[test]
fn the_worker_retires_stale_memos_and_their_blobs_on_its_maintenance_turn() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let home: Home<Press> = open(&disk, config());
    let presser = session(&home);
    let ids = sized(&plates(&presser, 3));
    ran.render(&home, &presser.pin().unwrap(), &ids).unwrap();
    drop((presser, home));

    let time = clock();
    let home: Home<NextPress> = open(&disk, config_at(time.clone()));
    let mut worker = home.worker().on_error(|e| panic!("{e}")).build().unwrap();
    worker.drain_due().unwrap();
    assert_eq!(retire(&home, MemoSweepLimits::new(1, 0)).rows_retired, 1);
    time.advance(Duration::from_secs(60)).unwrap();
    worker.wake();
    worker.drain_due().unwrap();
    assert_eq!(
        retire(&home, WHOLE),
        step(0, 0),
        "the turn retired the rest"
    );
    assert_eq!(reclaim(&home), 0, "and reclaimed what they held");
}
