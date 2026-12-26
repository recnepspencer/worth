//! Live pages and change streams of settled rows follow their witnesses.

use worth_query_host::{ChangeKind, ClassOwner, Frame, Pace};

use super::*;
use crate::suite::fixture::{Held, Seen};

fn page(world: &World) -> Held<Yard, Clashes> {
    Held::new(world.reader.live(Clashes, Pace::immediate()).unwrap())
}

#[test]
fn a_page_drops_the_row_whose_witness_left_and_takes_it_back() {
    let world = world(false, &[OWNERS[0], OWNERS[1], OWNERS[2], APART]);
    let mut page = page(&world);
    assert_eq!(page.poll(), Seen::Rows(1));
    world.place(1, APART);
    assert_eq!(page.poll(), Seen::Quiet, "nothing the reader sees changed");
    world.place(1, DENIED);
    assert_eq!(page.poll(), Seen::Rows(0));
    world.place(1, OWNERS[1]);
    assert_eq!(page.poll(), Seen::Rows(1));
}

#[test]
fn a_page_without_the_row_is_never_evaluated_again() {
    for (twin, readable) in [(true, &OWNERS[..]), (false, &OWNERS[..2])] {
        let world = world(twin, readable);
        let mut page = page(&world);
        assert_eq!(page.poll(), Seen::Rows(0));
        let evaluations = page.stats().evaluations;
        for scope in [DENIED, OWNERS[1]] {
            world.place(1, scope);
            assert_eq!(page.poll(), Seen::Quiet);
        }
        assert_eq!(page.stats().evaluations, evaluations);
    }
}

#[test]
fn a_change_stream_tells_a_row_removed_and_inserted_as_its_witness_moves() {
    for twin in [false, true] {
        let world = world(twin, &[OWNERS[0], OWNERS[1], OWNERS[2], APART]);
        let mut changes = world.reader.changes().unwrap();
        let row = clashes(&world.pin()).first().map(|row| row.0);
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
