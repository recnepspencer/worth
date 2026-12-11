//! A revocation reaches a live page at once, whatever it watches and
//! whatever its pace holds back: it wakes inside a debounce window and its
//! next poll drops every row the principal may no longer read.

use std::sync::atomic::Ordering;
use std::time::Duration;

use worth_query_host::{GrantTarget, Pace, TickSpan};

use super::super::fixture::{text, Seen, SCOPE};
use super::{held, insert, matches_fresh, set, world, Account, TopAccounts, World};

#[test]
fn a_revocation_inside_a_debounce_window_wakes_at_once_and_drops_the_rows() {
    let World {
        clock,
        home,
        editor,
        viewer,
    } = world();
    let row = insert(&editor, "visible", 1);
    insert(&editor, "also", 2);
    let pace = Pace::debounce(TickSpan::new(1_000_000).unwrap());
    let (mut page, wakes) = held(viewer.live(TopAccounts, pace).unwrap());
    assert_eq!(page.poll(), Seen::Rows(2));
    set(&editor, row, Account::LABEL, text("held"));
    assert_eq!(page.poll(), Seen::Pending, "the debounce holds the edit");
    let woken = wakes.load(Ordering::SeqCst);
    clock.advance(Duration::from_millis(100)).unwrap();
    let governance = home.governance();
    let grant = governance.grant_id(b"viewer");
    governance.revoke(GrantTarget::Scope(SCOPE), grant).unwrap();
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        woken + 1,
        "the revocation wakes it at once"
    );
    let before = page.stats().evaluations;
    assert_eq!(page.poll(), Seen::Rows(0), "every revoked row is gone");
    assert_eq!(page.stats().evaluations, before + 1, "evaluated at once");
    matches_fresh(&page, &viewer);
}
