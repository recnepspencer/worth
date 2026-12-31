//! A revocation reaches a live page at once, whatever it watches and
//! whatever its pace holds back: it wakes inside a debounce window and its
//! next poll drops every row the principal may no longer read.

use std::sync::atomic::Ordering;
use std::time::Duration;
use worth_query_ops::OpsLiveExt;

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
    let grant = worth_query_host::grant_named(b"viewer");
    home.govern(|tx| tx.revoke(GrantTarget::Scope(SCOPE), grant))
        .unwrap();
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

#[test]
fn restoring_the_same_grant_cannot_release_output_queued_before_revocation() {
    use super::super::fixture::{grant, VIEWER};
    use super::OpenByCode;
    let World {
        home,
        editor,
        viewer,
        ..
    } = world();
    let row = insert(&editor, "visible", 1);
    let controller = viewer.live_streams().unwrap();
    let open = || {
        controller
            .live(OpenByCode { code: 1 }, Pace::immediate())
            .unwrap()
    };
    let (mut page, calls) = held(open());
    assert_eq!(page.poll(), Seen::Rows(1));
    let queued = page.delivery().unwrap();
    assert!(queued.is_continuous().unwrap());
    set(&editor, row, Account::RANK, 5);
    let target = GrantTarget::Scope(SCOPE);
    home.govern(|tx| tx.revoke(target, worth_query_host::grant_named(b"viewer")))
        .unwrap();
    assert!(!queued.is_continuous().unwrap());
    grant(&home, ("viewer", viewer.principal()), VIEWER, target);
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert!(!queued.is_continuous().unwrap());
    assert_eq!(page.poll(), Seen::Rows(1));
    assert_eq!(
        page.rows()[0].value(Account::RANK).unwrap().present(),
        Some(5)
    );
    assert!(!queued.is_continuous().unwrap());
    let fresh = open();
    assert!(fresh.delivery().unwrap().is_continuous().unwrap());
}
