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

use worth_query_decl::{Declares, Query, Rights, WorthQuery};
use worth_query_host::{
    Acted, Frame, Grant, GrantTarget, Home, ManualClock, Pace, RamDisk, RamMedia, RowDelta, Run,
    Session, SnapshotRead, Stop,
};

use super::fixture::{
    clock, config_at, grant, open_on, part, principal, Cad, Edit, Held, Part, PartsByName,
    RefusedReads, Seen, EDITED_ELSEWHERE, EDITOR, SCOPE, VIEWER,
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
use worth_query_host::Clock;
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

#[test]
fn a_new_commit_cannot_defer_a_failed_first_or_authority_read_behind_pacing() {
    use super::fixture::{Edit, Held, Part};
    use worth_query_host::{Acted, ExecutionStop, Run};

    for pace in [
        Pace::debounce(span(1_000_000)),
        Pace::throttle(span(1_000_000), false),
    ] {
        for posture in [false, true] {
            let config = super::fixture::config().execution(worth_query_host::ExecutionProfile {
                queries: Some(super::fixture::budget(3, u64::MAX)),
                live_evaluations: Some(super::fixture::budget(3, u64::MAX)),
                ..Default::default()
            });
            let home = open_on(RamMedia::new(&RamDisk::new()), config);
            let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
            let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
            insert(&editor, "first", 1);
            let extra = insert(&editor, "extra", 2);
            if posture {
                deny(&home, &reader);
            }
            let mut page = Held::new(reader.live(PartsByName, pace).unwrap().fold(Part::X));
            if posture {
                assert_eq!(page.poll(), Seen::Rows(0));
                home.govern(|tx| {
                    tx.revoke(
                        GrantTarget::Scope(SCOPE),
                        worth_query_host::grant_named(b"reader denied"),
                    )
                })
                .unwrap();
            }
            assert_eq!(
                page.try_poll().unwrap_err().interruption(),
                Some(Stop::Execution(ExecutionStop::BudgetExceeded))
            );
            let attempts = page.stats().evaluations;
            assert_eq!(page.poll(), Seen::Pending);
            assert_eq!(page.stats().evaluations, attempts);
            editor
                .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| w.delete(extra))
                .and_then(Acted::executed)
                .unwrap();
            assert_eq!(page.poll(), Seen::Rows(1), "{pace:?}, posture {posture}");
            assert_eq!(page.folded().unwrap().count, 1);
            assert_eq!(page.stats().evaluations, attempts + 1);
        }
    }
}

#[test]
fn backoff_starts_at_failure_even_when_a_gate_opens_during_the_read_or_backoff() {
    for window in [4_000, 5_500, 10_000] {
        let (time, _home, editor) = split_clock();
        let mut page = live(&editor, Pace::debounce(span(window)));
        time.fail_at.store(5_000_000, SeqCst);
        assert_eq!(page.poll(), Seen::Pending);
        assert_eq!(page.stats().evaluations, 1);
        assert_eq!(
            page.next_wake().unwrap().get(),
            if window == 5_500 { 5_500 } else { 6_000 }
        );
        for now in [5_000, 5_500, 5_999] {
            time.nanos.store(now * 1_000, SeqCst);
            assert_eq!(page.poll(), Seen::Pending);
            assert_eq!(page.stats().evaluations, 1);
        }
        assert_eq!(page.next_wake().unwrap().get(), 6_000);
        time.nanos.store(6_000_000, SeqCst);
        assert_eq!(page.poll(), Seen::Rows(0));
        assert_eq!(page.stats().evaluations, 2);
        assert_eq!(
            page.next_wake().map(|t| t.get()),
            (window > 6_000).then_some(window)
        );
    }
}

#[test]
fn an_unreachable_native_deadline_is_refused_before_the_first_page() {
    // The first deadline is out of range directly. In the second case
    // only the debounce fits, with the failed read's backoff beyond it.
    for (remaining, attempts) in [(999, 0), (50_000, 1)] {
        let (time, _home, editor) = split_clock();
        let now = u64::MAX - remaining;
        time.nanos.store(now, SeqCst);
        if attempts == 1 {
            time.fail_at.store(now, SeqCst);
        }
        let mut page = live(&editor, Pace::debounce(span(1)));
        let error = page.try_poll().unwrap_err();
        assert!(matches!(error, worth_query_host::Error::Relational(e)
            if matches!(*e, worth_relational::Error::Signal(worth_signal::Error::TimeOverflow))));
        assert_eq!(page.stats().evaluations, attempts);
        assert_eq!(page.next_wake(), None);
    }
}

#[test]
fn an_overflowing_retry_preserves_forced_refresh_after_delivery() {
    for pace in [Pace::immediate(), Pace::debounce(span(1))] {
        let (time, home, editor) = split_clock();
        let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
        insert(&editor, "first", 1);
        deny(&home, &reader);
        let now = u64::MAX - 50_000;
        time.nanos.store(now, SeqCst);
        let mut page = live(&reader, pace);
        assert_eq!(page.poll(), Seen::Rows(0));

        home.govern(|tx| {
            tx.revoke(
                GrantTarget::Scope(SCOPE),
                worth_query_host::grant_named(b"reader denied"),
            )
        })
        .unwrap();
        time.fail_at.store(now, SeqCst);
        for _ in 0..2 {
            let error = page.try_poll().unwrap_err();
            assert!(matches!(error, worth_query_host::Error::Relational(e)
                if matches!(*e, worth_relational::Error::Signal(worth_signal::Error::TimeOverflow))));
            assert_eq!(page.next_wake(), None);
            assert_eq!(page.stats().evaluations, 2);
        }

        insert(&editor, "second", 2);
        assert_eq!(page.poll(), Seen::Rows(2));
        assert_eq!(page.stats().evaluations, 3);
    }
}

/// Everything `reader` is told by a change stream and by a debounced page of
/// `query`, byte for byte, while `show` lands commits it sees, `hide` moves
/// what it does not, and the `nth` wall reading of some polls is refused;
/// and whether any of those polls read the clock so often.
pub(super) fn told_beside<P: Declares<Query, Q>, Q: WorthQuery>(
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
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.in_scope(EDITED_ELSEWHERE[0]).insert(part("hidden", 0, 0))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let set_x = |row, x| {
        editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                w.set(row, Part::X, x)
            })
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

#[test]
fn hidden_commits_beside_a_poll_refused_at_any_step_are_told_as_none() {
    tells_nothing_hidden(told_beside_a_hidden_part);
}

#[test]
fn display_withdraws_before_gesture_deferral_and_at_each_read_boundary() {
    use super::live_frames::{install, offered};
    use worth_query_decl::{Ability, Disclosed};
    use worth_query_host::{Accepted, DisplayFrame, MAIN};
    for boundary in 0..3 {
        let (_clock, home, editor, reader) = reading();
        let row = insert(&editor, "priced", 3);
        grant(
            &home,
            ("sensitive", reader.principal()),
            &[Ability::ReadSensitive],
            GrantTarget::Scope(SCOPE),
        );
        let mut d = reader.live_display().unwrap();
        install(&mut d);
        assert_eq!(
            d.shown().unwrap().pin().view(row).unwrap().cost.present(),
            Some(30)
        );
        insert(&editor, "other", 2);
        let held = offered(&mut d);
        if boundary == 0 {
            home.govern(|tx| {
                tx.revoke(
                    GrantTarget::Scope(SCOPE),
                    worth_query_host::grant_named(b"sensitive"),
                )
            })
            .unwrap();
            assert!(matches!(d.poll().unwrap(), DisplayFrame::Withdrawn));
            assert!(d.shown().is_none());
            let next = offered(&mut d);
            assert_eq!(d.accept(held).unwrap(), Accepted::Superseded);
            assert_eq!(
                next.shown().pin().view(row).unwrap().cost,
                Disclosed::Withheld
            );
        } else {
            home.govern(|tx| {
                tx.grant(&Grant::deny(
                    worth_query_host::grant_named(b"enter denied"),
                    reader.principal(),
                    Rights::of(&[Ability::Enter]),
                    GrantTarget::Branch(MAIN),
                ))
            })
            .unwrap();
            if boundary == 1 {
                assert!(held.shown().pin().view(row).is_err());
                assert!(d.withdrawn().unwrap());
            } else {
                assert_eq!(d.accept(held).unwrap(), Accepted::Withdrawn);
            }
            assert!(d.shown().is_none());
        }
    }
}
