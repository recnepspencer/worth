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

/// Registration order interleaves watches. Dispatch order is by watch,
/// then interest, even after the opener drops and both keys hit.
#[test]
fn overlapping_destinations_follow_the_proved_callback_order() {
    use super::{ByRank, OpenByCode};
    use std::sync::{Arc, Mutex};

    let World {
        editor,
        viewer,
        home,
        ..
    } = world();
    let row = insert(&editor, "one", 1);
    let shared = viewer.live_streams().unwrap();
    let pace = Pace::immediate();
    let mut opener = shared.live(OpenByCode { code: 1 }, pace).unwrap();
    let mut other = viewer.live(OpenByCode { code: 2 }, pace).unwrap();
    let mut sibling = shared.live(OpenByCode { code: 2 }, pace).unwrap();
    let mut broad = shared.live(ByRank { rank: 30 }, pace).unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let record = |id| {
        let calls = calls.clone();
        move || calls.lock().unwrap().push(id)
    };
    opener.on_dirty(record(0)).unwrap();
    other.on_dirty(record(1)).unwrap();
    sibling.on_dirty(record(2)).unwrap();
    broad.on_dirty(record(3)).unwrap();
    opener.poll().unwrap();
    other.poll().unwrap();
    sibling.poll().unwrap();
    broad.poll().unwrap();
    set(&editor, row, Account::RANK, 2);
    opener.poll().unwrap();
    broad.poll().unwrap();
    set(&editor, row, Account::CODE, 2);
    drop(opener);
    other.poll().unwrap();
    sibling.poll().unwrap();
    broad.poll().unwrap();
    set(&editor, row, Account::RANK, 3);
    assert_eq!(
        *calls.lock().unwrap(),
        super::predicates::wake_vector("dispatchVector")
    );
    drop((other, sibling, broad));
    assert_eq!(home.census().unwrap().live_subscriptions, 0);
}
