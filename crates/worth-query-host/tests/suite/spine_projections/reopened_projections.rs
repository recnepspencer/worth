//! A projection settled to nothing (a key with an absent part) is kept
//! across a checkpoint like any settled output: the reopened home settles
//! the key once its last part is written, and claims it.

use worth_query_host::RamDisk;

use super::{edit, insert, is_unique_refusal, slate_on, slot, Slot};

#[test]
fn a_key_left_incomplete_across_a_checkpoint_is_claimed_once_completed() {
    let disk = RamDisk::new();
    let (home, session) = slate_on(&disk, "before");
    let row = insert(
        &session,
        Slot {
            a: Some(1),
            ..slot(0, 1, "row", "kept")
        },
    );
    drop(session);
    home.checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let (_home, session) = slate_on(&disk, "after");
    edit(&session, |w| w.set(row, Slot::B, Some(2))).unwrap();
    let refused = edit(&session, |w| {
        w.insert(Slot {
            a: Some(1),
            b: Some(2),
            ..slot(2, 3, "twin", "row")
        })
    })
    .unwrap_err();
    assert!(is_unique_refusal(&refused), "{refused}");
}
