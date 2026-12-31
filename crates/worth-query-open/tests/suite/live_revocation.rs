//! A live query never delivers a page decided under authority since revoked:
//! its first page is evaluated at its first poll, and a change of its
//! principal's posture evaluates at once, through any debounce or
//! throttle window. A leading throttle evaluates the first change of a
//! window at once and holds the rest to its end; a trailing one holds
//! every change to the end of its window. A posture move is patched like
//! any other change: under a relation-bound policy the posture also names
//! the head's relation epoch, so resetting on it would tell the reader a
//! relation it cannot see moved. A commit it cannot see leaves nothing
//! behind either when a poll beside it fails.

use std::sync::atomic::AtomicUsize;
use std::sync::Arc;
use std::time::Duration;
use worth_query_ops::{OpsLiveExt, OpsSessionExt};

use worth_query_decl::lowering::{Declares, Query, WorthQuery};
use worth_query_decl::Rights;
use worth_query_host::{
    Acted, Frame, Grant, GrantTarget, Home, Pace, RowDelta, Run, Session, SnapshotRead,
};
use worth_query_open::{ManualClock, RamDisk, RamMedia};

use super::fixture::{
    clock, config_at, grant, open_on, principal, Cad, Held, PartsByName, RefusedReads, Seen,
    EDITED_ELSEWHERE, EDITOR, SCOPE, VIEWER,
};
use super::live_queries::{clocked, insert, live, span};

fn reading() -> (Arc<ManualClock>, Home<Cad>, Session<Cad>, Session<Cad>) {
    let (clock, home, editor) = clocked();
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    (clock, home, editor, reader)
}

/// Denies the reader every row of the shared scope.
fn deny(home: &Home<Cad>, reader: &Session<Cad>) {
    let id = worth_query_host::grant_named(b"reader denied");
    let rights = Rights::of(VIEWER);
    let denial = Grant::deny(id, reader.principal(), rights, GrantTarget::Scope(SCOPE));
    home.govern(|tx| tx.grant(&denial)).unwrap();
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

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use worth_query_decl::Timestamp;
use worth_query_open::Clock;
use worth_value::MonotonicInstant;

struct Split {
    wall: Arc<ManualClock>,
    nanos: AtomicU64,
    fail_at: AtomicU64,
    fail_read: AtomicBool,
}

impl Clock for Split {
    fn monotonic(&self) -> MonotonicInstant {
        let start = self.nanos.load(SeqCst);
        let end = self.fail_at.swap(0, SeqCst);
        if end != 0 {
            // Cursor admission succeeded. Fail the next read inside evaluation.
            self.nanos.store(end, SeqCst);
            self.fail_read.store(true, SeqCst);
        }
        MonotonicInstant::from_nanos(start)
    }
    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        if self.fail_read.swap(false, SeqCst) {
            return Err(worth_value::Error::OutOfRange { what: "clock" });
        }
        self.wall.wall()
    }
}

fn split_clock() -> (Arc<Split>, Home<Cad>, Session<Cad>) {
    let time = Arc::new(Split {
        wall: clock(),
        nanos: 0.into(),
        fail_at: 0.into(),
        fail_read: false.into(),
    });
    let config = super::fixture::config_at(time.clone());
    let home = open_on(RamMedia::new(&RamDisk::new()), config);
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    (time, home, editor)
}

#[test]
fn elapsed_time_alone_releases_a_paced_reader_and_retries_its_failed_refresh() {
    let (time, _home, editor) = split_clock();
    time.nanos.store(1, SeqCst);
    let streams = editor.live_streams().unwrap();
    let open = |pace| streams.live(PartsByName, pace).unwrap();
    let mut fast = open(Pace::immediate());
    let mut slow = open(Pace::debounce(span(5)));
    assert!(matches!(fast.poll().unwrap(), Frame::Reset(_)));
    assert!(matches!(slow.poll().unwrap(), Frame::Reset(_)));
    insert(&editor, "both", 1);
    assert!(matches!(slow.poll().unwrap(), Frame::Pending { until } if until.get()==6));
    assert!(matches!(fast.poll().unwrap(), Frame::Delta(_)));
    time.wall.advance(Duration::from_secs(90)).unwrap();
    time.nanos.store(5_000, SeqCst);
    assert!(matches!(slow.poll().unwrap(), Frame::Pending { .. }));
    assert_eq!(slow.stats().evaluations, 1);
    time.nanos.store(5_001, SeqCst);
    time.fail_at.store(5_001, SeqCst);
    assert!(matches!(slow.poll().unwrap(), Frame::Pending { until } if until.get() == 1_006));
    assert_eq!(slow.next_wake().unwrap().get(), 1_006);
    time.nanos.store(1_005_000, SeqCst);
    assert!(matches!(slow.poll().unwrap(), Frame::Pending { .. }));
    assert_eq!(slow.stats().evaluations, 2);
    time.nanos.store(1_005_001, SeqCst);
    assert!(matches!(slow.poll().unwrap(), Frame::Delta(_)));
    assert!(slow.next_wake().is_none());
}

/// Everything `reader` is told by a change stream and by a debounced page of
/// `query`, byte for byte, while `show` lands commits it sees, `hide` moves
/// what it does not, and the `nth` wall reading of some polls is refused;
/// and whether any of those polls read the clock so often.
pub(super) fn told_beside<
    P: worth_query_decl::lowering::ProgramScope + Declares<Query, Q>,
    Q: WorthQuery,
>(
    (clock, nth): (&RefusedReads, u64),
    reader: &Session<P>,
    query: Q,
    mut show: impl FnMut(),
    mut hide: impl FnMut(),
) -> (Vec<String>, bool) {
    let mut stream = reader.changes().unwrap();
    let mut page = Held::new(reader.live(query, Pace::debounce(span(5_000))).unwrap());
    let woken = Arc::new(AtomicUsize::new(0));
    let counter = woken.clone();
    let count = move || {
        counter.fetch_add(1, SeqCst);
    };
    stream.on_dirty(count.clone()).unwrap();
    page.on_dirty(count).unwrap();
    let (mut told, mut ever) = (Vec::new(), false);
    let mut poll = |refused: Option<u64>| {
        let (frame, seen) = match refused {
            None => (stream.poll(), page.try_poll()),
            Some(nth) => {
                let (frame, streamed) = clock.refusing(nth, || stream.poll());
                let (seen, paged) = clock.refusing(nth, || page.try_poll());
                ever |= streamed || paged;
                (frame, seen)
            }
        };
        told.push(format!(
            "{frame:?} {seen:?} {:?} {} {:?} {:?} {:?} {}",
            page.rows(),
            page.stats().evaluations,
            page.next_wake(),
            page.next_posture_boundary(),
            stream.next_posture_boundary(),
            woken.load(SeqCst),
        ));
    };
    poll(None);
    clock.advance(Duration::from_millis(10));
    poll(None);
    // Beside no visible change: a refused poll has nothing to remember.
    hide();
    poll(Some(nth));
    hide();
    poll(None);
    clock.advance(Duration::from_millis(10));
    poll(None);
    // Beside one: refused as it arrives, then again as its page evaluates.
    show();
    hide();
    poll(Some(nth));
    hide();
    poll(None);
    clock.advance(Duration::from_millis(5));
    hide();
    poll(Some(nth));
    for _ in 0..3 {
        hide();
        clock.advance(Duration::from_millis(2));
        poll(None);
    }
    (told, ever)
}

/// Holds two homes, one with hidden movement and one without, to telling
/// their readers alike whichever wall reading of `told`'s polls is refused.
pub(super) fn tells_nothing_hidden(told: impl Fn(bool, u64) -> (Vec<String>, bool)) {
    for nth in 1.. {
        let (beside, reached) = told(true, nth);
        let (alone, _) = told(false, nth);
        assert_eq!(beside.len(), alone.len());
        for (at, (beside, alone)) in beside.iter().zip(&alone).enumerate() {
            assert_eq!(beside, alone, "reading {nth} refused, poll {at}");
        }
        if !reached {
            assert!(nth > 4, "polls read the clock at every step");
            break;
        }
    }
}

/// [`told_beside`] a part the reader may not see, edited or left alone.
fn told_beside_a_hidden_part(edited: bool, nth: u64) -> (Vec<String>, bool) {
    let clock = RefusedReads::new();
    let home = open_on(RamMedia::new(&RamDisk::new()), config_at(clock.clone()));
    let editor = principal(&home, "editor", EDITOR);
    let elsewhere = GrantTarget::Scope(EDITED_ELSEWHERE[0]);
    grant(&home, ("editor elsewhere", editor), EDITOR, elsewhere);
    let editor = home.session(editor).unwrap();
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    // Edited, never inserted: a row's id also counts the commits before it.
    let shown = insert(&editor, "shown", 1);
    let hidden = editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: Some((EDITED_ELSEWHERE[0]).get()),
            name: crate::suite::fixture::text("hidden"),
            x: 0,
            y: 0,
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let set_x = |row, x| {
        editor
            .act(Run::fresh(crate::suite::fixture::SetPartX { part: row, x }))
            .and_then(Acted::executed)
            .unwrap();
    };
    let mut x = 0;
    told_beside(
        (&clock, nth),
        &reader,
        PartsByName,
        || set_x(shown, 2),
        || {
            x += 1;
            if edited {
                set_x(hidden, x);
            }
        },
    )
}

mod retries;
