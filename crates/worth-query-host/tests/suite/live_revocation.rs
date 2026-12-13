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

use worth_query_host::{
    Frame, Grant, GrantTarget, Home, ManualClock, Pace, RamDisk, RamMedia, Rights, RowDelta,
    Session,
};

use super::fixture::{clock, open_on, principal, Cad, PartsByName, Seen, EDITOR, SCOPE, VIEWER};
use super::live_queries::{clocked, insert, live, span};

fn reading() -> (Arc<ManualClock>, Home<Cad>, Session<Cad>, Session<Cad>) {
    let (clock, home, editor) = clocked();
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    (clock, home, editor, reader)
}

/// Denies the reader every row of the shared scope.
fn deny(home: &Home<Cad>, reader: &Session<Cad>) {
    let governance = home.governance();
    let id = governance.grant_id(b"reader denied");
    let rights = Rights::of(VIEWER);
    let denial = Grant::deny(id, reader.principal(), rights, GrantTarget::Scope(SCOPE));
    governance.grant(&denial).unwrap();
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
        insert(&editor, "visible", 1);
        let mut page = live(&reader, pace);
        assert_eq!(page.stats().evaluations, 0);
        deny(&home, &reader);
        assert_eq!(page.poll(), Seen::Rows(0), "{pace:?}");
    }
}

#[test]
fn a_posture_move_patches_the_page_like_any_other_change() {
    let (_clock, home, editor, reader) = reading();
    let first = insert(&editor, "first", 1);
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
        insert(&editor, "held", 1);
        assert!(page.poll() == Seen::Pending, "{pace:?} holds the change");
        clock.advance(Duration::from_millis(100)).unwrap();
        deny(&home, &reader);
        let before = page.stats().evaluations;
        assert_eq!(page.poll(), Seen::Pending, "{pace:?}");
        assert_eq!(page.stats().evaluations, before + 1);
        clock.advance(Duration::from_secs(2)).unwrap();
        assert_eq!(page.poll(), Seen::Quiet);
        assert_eq!(page.stats().evaluations, before + 2);
    }
}

#[test]
fn leading_and_trailing_throttles_release_the_latest_change_at_the_window_end() {
    for leading in [true, false] {
        let (clock, _home, editor, reader) = reading();
        let mut page = live(&reader, Pace::throttle(span(1_000_000), leading));
        assert_eq!(page.poll(), Seen::Rows(0));
        clock.advance(Duration::from_secs(2)).unwrap();
        assert_eq!(page.poll(), Seen::Quiet);
        insert(&editor, "a", 1);
        let first = if leading {
            Seen::Rows(1)
        } else {
            Seen::Pending
        };
        assert_eq!(page.poll(), first);
        let before = page.stats().evaluations;
        insert(&editor, "b", 1);
        clock.advance(Duration::from_micros(999_999)).unwrap();
        assert_eq!(page.poll(), Seen::Pending);
        assert_eq!(page.stats().evaluations, before);
        clock.advance(Duration::from_micros(1)).unwrap();
        assert_eq!(page.poll(), Seen::Rows(2));
        assert_eq!(page.stats().evaluations, before + 1);
    }
}

#[test]
fn elapsed_time_alone_releases_a_paced_reader_and_retries_its_failed_refresh() {
    use std::sync::atomic::{AtomicU64, AtomicU8, Ordering::SeqCst};
    use worth_query_host::{Clock, Timestamp};
    use worth_value::MonotonicInstant;

    struct Split(Arc<ManualClock>, AtomicU64, AtomicU8);
    impl Clock for Split {
        fn monotonic(&self) -> MonotonicInstant {
            let nanos = self.1.load(SeqCst);
            if nanos == 5_001 {
                // Fail the first read inside evaluation, after cursor admission.
                let _ = self.2.compare_exchange(0, 1, SeqCst, SeqCst);
            }
            MonotonicInstant::from_nanos(nanos)
        }
        fn wall(&self) -> Result<Timestamp, worth_value::Error> {
            if self.2.compare_exchange(1, 2, SeqCst, SeqCst).is_ok() {
                return Err(worth_value::Error::OutOfRange { what: "clock" });
            }
            self.0.wall()
        }
    }
    let time = Arc::new(Split(clock(), 1.into(), 0.into()));
    let config = super::fixture::config_at(time.clone());
    let home = open_on(RamMedia::new(&RamDisk::new()), config);
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let streams = editor.live_streams().unwrap();
    let open = |pace| streams.live(PartsByName, pace).unwrap();
    let mut fast = open(Pace::immediate());
    let mut slow = open(Pace::debounce(span(5)));
    assert!(matches!(fast.poll().unwrap(), Frame::Reset(_)));
    assert!(matches!(slow.poll().unwrap(), Frame::Reset(_)));
    insert(&editor, "both", 1);
    assert!(matches!(slow.poll().unwrap(), Frame::Pending { until } if until.get()==6));
    assert!(matches!(fast.poll().unwrap(), Frame::Delta(_)));
    time.0.advance(Duration::from_secs(90)).unwrap();
    time.1.store(5_000, SeqCst);
    assert!(matches!(slow.poll().unwrap(), Frame::Pending { .. }));
    assert_eq!(slow.stats().evaluations, 1);
    time.1.store(5_001, SeqCst);
    assert!(slow.poll().is_err());
    assert_eq!(slow.next_wake().unwrap().get(), 1_006);
    time.1.store(1_005_000, SeqCst);
    assert!(matches!(slow.poll().unwrap(), Frame::Pending { .. }));
    assert_eq!(slow.stats().evaluations, 2);
    time.1.store(1_005_001, SeqCst);
    assert!(matches!(slow.poll().unwrap(), Frame::Delta(_)));
    assert!(slow.next_wake().is_none());
}
