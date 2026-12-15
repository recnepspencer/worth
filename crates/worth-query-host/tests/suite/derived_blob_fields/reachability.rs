//! An emitted blob stays while any retained commit holds it and is
//! reclaimed once none does.

use super::*;
use crate::suite::fixture::OWNER;
use worth_query_host::{ReclaimLimits, MAIN};

fn swept(home: &Home<Studio>) -> u64 {
    let report = home
        .storage()
        .reclaim_within_budget(ReclaimLimits::UNBOUNDED);
    report.unwrap().objects_removed
}

#[test]
fn an_emitted_blob_stays_while_a_branch_or_history_holds_it_and_goes_with_its_branch() {
    let disk = RamDisk::new();
    let home = open(RamMedia::new(&disk), config().recent_steps(1));
    let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
    let id = insert(&owner, scene(1, 5000, 1)).unwrap();
    let [frame] = frames(&owner.pin().unwrap())[..] else {
        panic!("one frame")
    };
    let fork = owner.branches().create("work").unwrap();
    owner.branches().switch(fork).unwrap();
    act(&owner, |d| d.set(id, Scene::SEED, 2)).unwrap();
    owner.branches().switch(MAIN).unwrap();
    act(&owner, |d| d.set(id, Scene::FRAMES, 0)).unwrap();
    assert!(frames(&owner.pin().unwrap()).is_empty());
    // The fork still holds its blobs and main's history its own.
    assert_eq!(swept(&home), 0);
    owner.branches().switch(fork).unwrap();
    assert_eq!(
        image(&owner.pin().unwrap(), frame),
        Some(picture(2, 0, 5000))
    );
    owner.branches().switch(MAIN).unwrap();
    owner.branches().delete("work").unwrap();
    // Only the fork held its image and mask.
    assert_eq!(swept(&home), 2);
    owner.history().undo().unwrap();
    assert_eq!(
        image(&owner.pin().unwrap(), frame),
        Some(picture(1, 0, 5000))
    );
    act(&owner, |d| d.set(id, Scene::SEED, 3)).unwrap();
    owner.history().undo().unwrap();
    // The redo future holds what the undone render attached.
    assert_eq!(swept(&home), 0);
    owner.history().redo().unwrap();
    assert_eq!(
        image(&owner.pin().unwrap(), frame),
        Some(picture(3, 0, 5000))
    );
}
