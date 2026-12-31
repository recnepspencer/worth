//! Live pages and change streams of settled rows follow their witnesses.

use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_ops::OpsSessionExt;

use worth_query_host::ChangeKind;

use worth_query_ops::ClassOwner;

use super::*;

#[test]
fn a_page_drops_the_row_whose_witness_left_and_takes_it_back() {
    let world = world(false, &[OWNERS[0], OWNERS[1], OWNERS[2], APART]);
    let mut page = world.page();
    assert_eq!(page.poll(), Seen::Rows(1));
    world.place(1, APART);
    assert_eq!(page.poll(), Seen::Quiet, "nothing the reader sees changed");
    world.place(1, DENIED);
    assert_eq!(page.poll(), Seen::Rows(0));
    world.place(1, OWNERS[1]);
    assert_eq!(page.poll(), Seen::Rows(1));
}

#[test]
fn a_page_without_the_row_is_never_woken() {
    for twin in [true, false] {
        // The part that moves is the one witness the reader never sees.
        let world = world(twin, &[OWNERS[0], OWNERS[2]]);
        let mut page = world.page();
        assert_eq!(page.poll(), Seen::Rows(0));
        let wakes = Arc::new(AtomicUsize::new(0));
        let woken = wakes.clone();
        let changes = page.live.notifications();
        changes
            .on_dirty(move || {
                woken.fetch_add(1, Ordering::Relaxed);
            })
            .unwrap();
        for scope in [DENIED, OWNERS[1]] {
            world.place(1, scope);
            assert_eq!(page.poll(), Seen::Quiet);
        }
        assert_eq!(wakes.load(Ordering::Relaxed), 0);
    }
}

#[test]
fn a_change_stream_tells_a_row_removed_and_inserted_as_its_witness_moves() {
    for twin in [false, true] {
        let world = world(twin, &[OWNERS[0], OWNERS[1], OWNERS[2], APART]);
        let mut changes = world.reader.changes().unwrap();
        let row = world.clashes(&world.pin()).first().map(|row| row.0);
        let mut told = |scope| {
            world.place(1, scope);
            let changes = match changes.poll().unwrap() {
                Frame::Delta(changes) => changes,
                Frame::Quiet => Vec::new(),
                other @ (Frame::Reset(_) | Frame::Pending { .. }) => panic!("{other:?}"),
            };
            let of_row = changes.into_iter().filter(|c| Some(c.entity) == row);
            of_row
                .map(|c| (c.kind, c.before_owner, c.after_owner))
                .collect::<Vec<_>>()
        };
        let unclassed = Some(ClassOwner::Unclassed);
        let once = |change| if twin { vec![] } else { vec![change] };
        assert_eq!(told(APART), []);
        assert_eq!(told(DENIED), once((ChangeKind::Removed, unclassed, None)));
        assert_eq!(told(DENIED), [], "told once");
        let back = (ChangeKind::Inserted, None, unclassed);
        assert_eq!(told(OWNERS[1]), once(back));
    }
}
