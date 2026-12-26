//! A live page of settled rows follows their witnesses.

use worth_query_host::Pace;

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
