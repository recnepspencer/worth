//! A live query never delivers a page decided under authority since revoked:
//! its first page is evaluated at its first poll, and a change of its
//! principal's posture evaluates at once, through any debounce or
//! throttle window. A leading throttle evaluates the first change of a
//! window at once and holds the rest to its end; a trailing one holds
//! every change to the end of its window. A posture move is patched like
//! any other change: under a relation-bound policy the posture also names
//! the head's relation epoch, so resetting on it would tell the reader a
//! relation it cannot see moved.

use std::sync::Arc;
use std::time::Duration;

use worth_query_decl::EntityRef;
use worth_query_host::{
    Acted, Frame, Grant, GrantTarget, Home, ManualClock, Pace, RamDisk, RamMedia, Rights, RowDelta,
    Run, Session, TickSpan,
};

use super::fixture::{clock, open_on, part, principal, Cad, Edit, Held, Part, PartsByName};
use super::fixture::{Seen, EDITOR, SCOPE, VIEWER};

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

fn live(reader: &Session<Cad>, pace: Pace) -> Held<Cad, PartsByName> {
    Held::new(reader.live(PartsByName, pace).unwrap())
}

fn span(micros: u64) -> TickSpan {
    TickSpan::new(micros).unwrap()
}

#[test]
fn a_revocation_before_the_first_poll_is_never_served_from_before_it() {
    for pace in [
        Pace::debounce(span(1_000_000)),
        Pace::throttle(span(1_000_000), false),
        Pace::throttle(span(1_000_000), true),
        Pace::immediate(),
    ] {
        let (_clock, home, editor, reader) = reading();
        insert(&editor, "visible");
        let mut page = live(&reader, pace);
        assert_eq!(
            page.stats().evaluations,
            0,
            "opening a live query evaluates nothing"
        );
        deny(&home, &reader);
        assert!(
            page.poll() == Seen::Rows(0),
            "{pace:?}: the first page is decided under the denial"
        );
    }
}

#[test]
fn a_posture_move_patches_the_page_like_any_other_change() {
    let (_clock, home, editor, reader) = reading();
    let first = insert(&editor, "first");
    let mut live = reader.live(PartsByName, Pace::immediate()).unwrap();
    assert!(matches!(live.poll().unwrap(), Frame::Reset(page) if page.rows().len() == 1));
    deny(&home, &reader);
    assert!(
        matches!(
            live.poll().unwrap(),
            Frame::Delta(deltas) if matches!(&deltas[..], [RowDelta::Leave(id)] if *id == first.id())
        ),
        "the denial removes the row it hides, as a patch"
    );
}

#[test]
fn a_revocation_inside_a_held_window_evaluates_at_once() {
    for pace in [
        Pace::debounce(span(1_000_000)),
        Pace::throttle(span(1_000_000), false),
    ] {
        let (clock, home, editor, reader) = reading();
        let mut page = live(&reader, pace);
        assert!(page.poll() == Seen::Rows(0));
        insert(&editor, "held");
        assert!(page.poll() == Seen::Pending, "{pace:?} holds the change");
        clock.advance(Duration::from_millis(100)).unwrap();
        deny(&home, &reader);
        let before = page.stats().evaluations;
        assert!(
            page.poll() == Seen::Pending,
            "{pace:?}: the denial finds nothing new to deliver; the held change still waits"
        );
        assert_eq!(
            page.stats().evaluations,
            before + 1,
            "{pace:?}: it evaluated at once"
        );
        clock.advance(Duration::from_secs(2)).unwrap();
        assert!(
            page.poll() == Seen::Quiet,
            "{pace:?}: the held change, let through, discloses nothing"
        );
    }
}

#[test]
fn a_leading_throttle_evaluates_the_first_change_at_once_and_holds_the_rest() {
    let (clock, _home, editor, reader) = reading();
    let mut page = live(&reader, Pace::throttle(span(1_000_000), true));
    assert!(page.poll() == Seen::Rows(0));
    clock.advance(Duration::from_secs(2)).unwrap();
    assert!(page.poll() == Seen::Quiet);
    insert(&editor, "a");
    assert!(
        page.poll() == Seen::Rows(1),
        "the window's first change passes at once"
    );
    insert(&editor, "b");
    clock.advance(Duration::from_millis(100)).unwrap();
    assert!(
        page.poll() == Seen::Pending,
        "a second change inside the window waits"
    );
    clock.advance(Duration::from_secs(1)).unwrap();
    assert!(page.poll() == Seen::Rows(2), "and passes when it closes");
}

#[test]
fn a_trailing_throttle_holds_every_change_to_the_end_of_its_window() {
    let (clock, _home, editor, reader) = reading();
    let mut page = live(&reader, Pace::throttle(span(1_000_000), false));
    assert!(page.poll() == Seen::Rows(0));
    clock.advance(Duration::from_secs(2)).unwrap();
    assert!(page.poll() == Seen::Quiet);
    insert(&editor, "a");
    assert!(
        page.poll() == Seen::Pending,
        "even the first change waits for the window's end"
    );
    let before = page.stats().evaluations;
    insert(&editor, "b");
    clock.advance(Duration::from_millis(500)).unwrap();
    assert!(page.poll() == Seen::Pending);
    clock.advance(Duration::from_secs(1)).unwrap();
    assert!(
        page.poll() == Seen::Rows(2),
        "both changes pass together at the window's end"
    );
    assert_eq!(page.stats().evaluations, before + 1, "in one evaluation");
}
