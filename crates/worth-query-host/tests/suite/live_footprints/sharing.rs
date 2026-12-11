//! A single audience can share disclosure work, never another query's
//! callback, delivery window, pacing or count of missed commits.
use super::super::fixture::{text, Seen};
use super::{held, insert, set, world, Account, Codes, Labels, World};
use std::sync::atomic::Ordering::SeqCst;
use worth_query_host::Pace;

#[test]
fn disjoint_fields_wake_and_lag_exactly_as_their_standalone_queries() {
    let World {
        home,
        viewer,
        editor,
        ..
    } = world();
    let row = insert(&editor, "one", 1);
    let shared = viewer.live_streams().unwrap();
    let pace = Pace::immediate();
    let (mut a, wa) = held(shared.live(Codes, pace).unwrap());
    let (mut b, wb) = held(shared.live(Labels, pace).unwrap());
    assert_eq!(home.census().unwrap().live_subscriptions, 1);
    let (mut alone, w_alone) = held(viewer.live(Labels, pace).unwrap());
    assert_eq!(a.poll(), Seen::Rows(1));
    assert_eq!(b.poll(), alone.poll());
    let before = b.stats();
    set(&editor, row, Account::CODE, 2);
    assert_eq!(wa.load(SeqCst), 1);
    assert_eq!(wb.load(SeqCst), 0);
    assert_eq!(a.poll(), Seen::Rows(1));
    assert_eq!(b.poll(), Seen::Quiet);
    assert_eq!(b.stats(), before);
    // An unpolled A overflows the default 256-entry window. B polls
    // first and must not steal A's pending lag or inherit it.
    for code in 3..270 {
        set(&editor, row, Account::CODE, code);
    }
    assert_eq!(b.poll(), alone.poll());
    assert_eq!(b.stats(), alone.stats());
    assert_eq!(b.stats(), before);
    assert_eq!(wb.load(SeqCst), w_alone.load(SeqCst));
    set(&editor, row, Account::LABEL, text("two"));
    assert_eq!(wb.load(SeqCst), 1);
    assert_eq!(a.poll(), Seen::Rows(1));
    let rearmed = wa.load(SeqCst);
    set(&editor, row, Account::CODE, 300);
    assert_eq!(wa.load(SeqCst), rearmed + 1);
    assert_eq!(b.poll(), alone.poll());
    assert_eq!(b.stats(), alone.stats());
    drop(a);
    let wakes = wa.load(SeqCst);
    set(&editor, row, Account::CODE, 500);
    assert_eq!(wa.load(SeqCst), wakes);
    assert_eq!(b.poll(), Seen::Quiet);
    assert_eq!(b.stats(), alone.stats());
    set(&editor, row, Account::LABEL, text("three"));
    assert_eq!(b.poll(), alone.poll());
    assert_eq!(b.stats(), alone.stats());
    drop(b);
    assert_eq!(home.census().unwrap().live_subscriptions, 1);
    drop(alone);
    assert_eq!(home.census().unwrap().live_subscriptions, 0);
}
