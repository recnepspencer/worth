//! Steps of one sweep may overlap, a worker's and an operator's: the one
//! that finishes late does not undo what the other has swept.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::super::fixture::ParkedReads;
use super::*;

#[test]
fn a_step_that_finishes_late_leaves_the_sweep_where_the_other_took_it() {
    let disk = RamDisk::new();
    let home: Home<Press> = open(&disk, config());
    let presser = session(&home);
    let ids = plates(&presser, 4);
    persist(&home, &presser.pin().unwrap(), &ids);
    drop(presser);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    home.close().unwrap();
    drop(home);

    let next = Arc::new(AtomicBool::new(false));
    let parks = Arc::clone(&next);
    let (media, parked) = ParkedReads::of(&disk, move |_, _| parks.swap(false, Ordering::SeqCst));
    let home: Home<Press> = Ran::default().open_on(media, config());
    next.store(true, Ordering::SeqCst);
    let late = std::thread::scope(|scope| {
        let short = scope.spawn(|| retire(&home, MemoSweepLimits::new(1, 64)));
        parked.arrived();
        assert_eq!(retire(&home, WHOLE), step(4, 0));
        parked.resume();
        short.join().unwrap()
    });
    assert_eq!(late, step(1, 0), "the other step ended the pass");
    assert_eq!(retire(&home, WHOLE), step(4, 0), "a new pass is whole");
}
