//! A watch never delivers a page decided under authority since revoked:
//! its first page is evaluated at its first poll, and a change of its
//! principal's posture evaluates at once, through any debounce or
//! throttle window. A leading throttle evaluates the first change of a
//! window at once and holds the rest to its end; a trailing one holds
//! every change to the end of its window.

use std::sync::Arc;
use std::time::Duration;

use worth_query_decl::EntityRef;
use worth_query_host::{
    Acted, Grant, GrantTarget, Home, ManualClock, QueryWatch, RamDisk, RamMedia, Rights, Run,
    Session, TickSpan, WatchDelivery, WatchPolicy,
};

use super::fixture::{clock, open_on, part, principal, Cad, Edit, Part, PartsByName, EDITOR};
use super::fixture::{SCOPE, VIEWER};

/// An editor and a reader of the shared scope, on a manual clock.
fn reading() -> (Arc<ManualClock>, Home<Cad>, Session<Cad>, Session<Cad>) {
    let clock = clock();
    let config = super::fixture::config_at(clock.clone());
    let home = open_on(RamMedia::new(&RamDisk::new()), config);
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    (clock, home, editor, reader)
}

fn insert(session: &Session<Cad>, name: &str) -> EntityRef<Part> {
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.insert(part(name, 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
}

/// Denies the reader every row of the shared scope.
fn deny(home: &Home<Cad>, reader: &Session<Cad>) {
    let governance = home.governance();
    let id = governance.grant_id(b"reader denied");
    let rights = Rights::of(VIEWER);
    let denial = Grant::deny(id, reader.principal(), rights, GrantTarget::Scope(SCOPE));
    governance.grant(&denial).unwrap();
}

enum Seen {
    Rows(usize),
    Pending,
    Quiet,
}

fn poll(watch: &mut QueryWatch<Cad, PartsByName>) -> Seen {
    match watch.poll().unwrap() {
        WatchDelivery::Changed(page) => Seen::Rows(page.rows().len()),
        WatchDelivery::Pending { .. } => Seen::Pending,
        WatchDelivery::Quiet => Seen::Quiet,
    }
}

fn span(micros: u64) -> TickSpan {
    TickSpan::new(micros).unwrap()
}

#[test]
fn a_revocation_before_the_first_poll_is_never_served_from_before_it() {
    for policy in [
        WatchPolicy::debounce(span(1_000_000)),
        WatchPolicy::throttle(span(1_000_000), false),
        WatchPolicy::throttle(span(1_000_000), true),
        WatchPolicy::immediate(),
    ] {
        let (_clock, home, editor, reader) = reading();
        insert(&editor, "visible");
        let mut watch = reader.watch_query(PartsByName, policy).unwrap();
        assert_eq!(watch.evaluations(), 0, "opening a watch evaluates nothing");
        deny(&home, &reader);
        assert!(
            matches!(poll(&mut watch), Seen::Rows(0)),
            "{policy:?}: the first page is decided under the denial"
        );
    }
}

#[test]
fn a_revocation_inside_a_held_window_evaluates_at_once() {
    for policy in [
        WatchPolicy::debounce(span(1_000_000)),
        WatchPolicy::throttle(span(1_000_000), false),
    ] {
        let (clock, home, editor, reader) = reading();
        let mut watch = reader.watch_query(PartsByName, policy).unwrap();
        assert!(matches!(poll(&mut watch), Seen::Rows(0)));
        insert(&editor, "held");
        assert!(
            matches!(poll(&mut watch), Seen::Pending),
            "{policy:?} holds the change"
        );
        clock.advance(Duration::from_millis(100)).unwrap();
        deny(&home, &reader);
        let before = watch.evaluations();
        assert!(
            matches!(poll(&mut watch), Seen::Pending),
            "{policy:?}: the denial finds nothing new to deliver; the held change still waits"
        );
        assert_eq!(
            watch.evaluations(),
            before + 1,
            "{policy:?}: it evaluated at once"
        );
        clock.advance(Duration::from_secs(2)).unwrap();
        assert!(
            matches!(poll(&mut watch), Seen::Quiet),
            "{policy:?}: the held change, let through, discloses nothing"
        );
    }
}

#[test]
fn a_leading_throttle_evaluates_the_first_change_at_once_and_holds_the_rest() {
    let (clock, _home, editor, reader) = reading();
    let mut watch =
        (reader.watch_query(PartsByName, WatchPolicy::throttle(span(1_000_000), true))).unwrap();
    assert!(matches!(poll(&mut watch), Seen::Rows(0)));
    clock.advance(Duration::from_secs(2)).unwrap();
    assert!(matches!(poll(&mut watch), Seen::Quiet));
    insert(&editor, "a");
    assert!(
        matches!(poll(&mut watch), Seen::Rows(1)),
        "the window's first change passes at once"
    );
    insert(&editor, "b");
    clock.advance(Duration::from_millis(100)).unwrap();
    assert!(
        matches!(poll(&mut watch), Seen::Pending),
        "a second change inside the window waits"
    );
    clock.advance(Duration::from_secs(1)).unwrap();
    assert!(
        matches!(poll(&mut watch), Seen::Rows(2)),
        "and passes when it closes"
    );
}

#[test]
fn a_trailing_throttle_holds_every_change_to_the_end_of_its_window() {
    let (clock, _home, editor, reader) = reading();
    let mut watch =
        (reader.watch_query(PartsByName, WatchPolicy::throttle(span(1_000_000), false))).unwrap();
    assert!(matches!(poll(&mut watch), Seen::Rows(0)));
    clock.advance(Duration::from_secs(2)).unwrap();
    assert!(matches!(poll(&mut watch), Seen::Quiet));
    insert(&editor, "a");
    assert!(
        matches!(poll(&mut watch), Seen::Pending),
        "even the first change waits for the window's end"
    );
    let before = watch.evaluations();
    insert(&editor, "b");
    clock.advance(Duration::from_millis(500)).unwrap();
    assert!(matches!(poll(&mut watch), Seen::Pending));
    clock.advance(Duration::from_secs(1)).unwrap();
    assert!(
        matches!(poll(&mut watch), Seen::Rows(2)),
        "both changes pass together at the window's end"
    );
    assert_eq!(watch.evaluations(), before + 1, "in one evaluation");
}
