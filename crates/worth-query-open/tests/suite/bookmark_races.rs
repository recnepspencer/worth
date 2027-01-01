//! Bookmarks under a racing writer: removing a bookmark never destroys
//! one recreated under its name meanwhile, and listing bookmarks or lines
//! while another session removes one reads one consistent root. Bookmark
//! races use a fixed clock reading. Retention also races independent
//! branches because line lookup does not consult the clock.

use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, ThreadId};
use worth_query_ops::OpsSessionExt;

use worth_query_decl::Timestamp;
use worth_query_host::{Acted, HistoryStep, Home, Run, Session, SnapshotRead};
use worth_query_open::{Clock, ManualClock, RamDisk, RamMedia};
use worth_value::MonotonicInstant;

use super::fixture::{open_on, principal, text, Cad, InsertPart, EDITOR};

type Race = Box<dyn FnOnce() + Send>;

/// A clock that, armed, runs a racing operation to completion on another
/// thread at the arming thread's `nth` wall reading.
pub(super) struct RaceClock {
    time: ManualClock,
    armed: Mutex<Option<(ThreadId, usize, Race)>>,
}

impl RaceClock {
    pub(super) fn advance(&self, elapsed: std::time::Duration) {
        self.time.advance(elapsed).unwrap();
    }

    pub(super) fn arm(&self, nth: usize, race: impl FnOnce() + Send + 'static) {
        let armed = (thread::current().id(), nth, Box::new(race) as Race);
        *self.armed.lock().unwrap_or_else(PoisonError::into_inner) = Some(armed);
    }

    /// Whether the armed race ran.
    pub(super) fn ran(&self) -> bool {
        self.armed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
    }
}

impl Clock for RaceClock {
    fn monotonic(&self) -> MonotonicInstant {
        self.time.monotonic()
    }

    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        let due = {
            let mut armed = self.armed.lock().unwrap_or_else(PoisonError::into_inner);
            match armed.as_mut() {
                Some((on, 0, _)) if *on == thread::current().id() => armed.take(),
                Some((on, nth, _)) if *on == thread::current().id() => {
                    *nth -= 1;
                    None
                }
                _ => None,
            }
        };
        if let Some((_, _, race)) = due {
            thread::spawn(race).join().expect("the race completes");
        }
        self.time.wall()
    }
}

/// A home on `clock` with two editor sessions: the one under test and the
/// racing one.
fn raced_home(clock: &Arc<RaceClock>) -> (Home<Cad>, Session<Cad>, Session<Cad>) {
    let config = super::fixture::config_at(Arc::<RaceClock>::clone(clock));
    let home = open_on(RamMedia::new(&RamDisk::new()), config);
    let editor = principal(&home, "editor", EDITOR);
    let (tested, racing) = (home.session(editor).unwrap(), home.session(editor).unwrap());
    (home, tested, racing)
}

pub(super) fn race_clock() -> Arc<RaceClock> {
    Arc::new(RaceClock {
        time: ManualClock::new(Timestamp::from_unix_micros(1_000_000)),
        armed: Mutex::new(None),
    })
}

fn edit(session: &Session<Cad>, y: i64) {
    let (bolt, _) = session
        .act(Run::fresh(InsertPart {
            scope: None,
            name: text("bolt"),
            x: 0,
            y,
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(session.pin().unwrap().view(bolt).unwrap().y, y);
}

#[test]
fn removing_a_bookmark_spares_one_recreated_under_its_name_meanwhile() {
    let clock = race_clock();
    let (_home, tested, racing) = raced_home(&clock);
    edit(&tested, 1);
    tested
        .history()
        .bookmark(worth_query_host::BookmarkOp::Create("mark"))
        .unwrap();
    edit(&tested, 2);
    let recreated = tested.pin().unwrap().commit();
    // Once `tested` has read the bookmark, the racing session removes it
    // and bookmarks the new head under the same name.
    clock.arm(0, move || {
        racing
            .history()
            .bookmark(worth_query_host::BookmarkOp::Remove("mark"))
            .unwrap();
        racing
            .history()
            .bookmark(worth_query_host::BookmarkOp::Create("mark"))
            .unwrap();
    });
    let removed = tested
        .history()
        .bookmark(worth_query_host::BookmarkOp::Remove("mark"));
    assert!(clock.ran(), "the race interleaved");
    assert!(
        matches!(removed, Err(ref e) if e.code() == "HOST_UNKNOWN_BOOKMARK"),
        "{removed:?}"
    );
    let marks = tested.history().bookmarks().unwrap();
    assert_eq!(marks.len(), 1, "the recreated bookmark survives");
    assert_eq!(marks[0].commit(), recreated);
    let Some(HistoryStep::Selected { head, .. }) = tested
        .history()
        .bookmark(worth_query_host::BookmarkOp::Goto("mark"))
        .unwrap()
    else {
        panic!("the recreated bookmark's pin still stands")
    };
    assert_eq!(head.head(), recreated);
}

#[test]
fn listing_bookmarks_and_lines_while_they_are_removed_reads_one_consistent_root() {
    const MARKS: usize = 40;
    let (_home, tested, racing) = raced_home(&race_clock());
    for mark in 0..MARKS {
        tested
            .history()
            .bookmark(worth_query_host::BookmarkOp::Create(&format!(
                "mark-{mark}"
            )))
            .unwrap();
    }
    let lines = tested.history().lines().unwrap().len();
    let remover = thread::spawn(move || {
        for mark in 0..MARKS {
            racing
                .history()
                .bookmark(worth_query_host::BookmarkOp::Remove(&format!(
                    "mark-{mark}"
                )))
                .unwrap();
        }
    });
    let mut listed = MARKS;
    while !remover.is_finished() {
        let marks = tested.history().bookmarks().unwrap();
        assert!(marks.len() <= listed, "a removed bookmark never returns");
        listed = marks.len();
        assert_eq!(tested.history().lines().unwrap().len(), lines);
    }
    remover.join().unwrap();
    assert!(tested.history().bookmarks().unwrap().is_empty());
}

#[test]
fn undo_tolerates_a_keeper_deleted_by_another_branch_during_the_scan() {
    use std::sync::Barrier;
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        super::fixture::config().delivery(worth_query_open::DeliveryPolicy {
            recent_steps: 1,
            ..Default::default()
        }),
    );
    let actor = principal(&home, "editor", EDITOR);
    let main = home.session(actor).unwrap();
    let other = home.session(actor).unwrap();
    let fork = other.branches().create("other").unwrap();
    other.branches().switch(fork).unwrap();
    // Only retention crosses branches. Each undo can retire the line
    // the other session just listed, but neither can move the other's head.
    let start = Barrier::new(2);
    let race = |session: Session<Cad>| {
        start.wait();
        for y in 1..=32 {
            let prior = session.pin().unwrap().commit();
            edit(&session, y);
            let result = session.history().undo(&session.branch_head().unwrap());
            let arrived = session.pin().unwrap().commit();
            assert!(
                matches!(result, Ok(HistoryStep::Moved { head, .. }) if head.head() == prior),
                "{result:?}"
            );
            assert_eq!(arrived, prior);
        }
    };
    thread::scope(|scope| {
        let contender = scope.spawn(|| race(other));
        race(main);
        contender.join().unwrap();
    });
}

#[test]
fn closing_at_publication_cannot_turn_a_landed_history_move_into_a_refusal() {
    for returning in [false, true] {
        let (home, editor, _) = raced_home(&race_clock());
        edit(&editor, 1);
        editor
            .history()
            .bookmark(worth_query_host::BookmarkOp::Create("start"))
            .unwrap();
        let saved = editor.pin().unwrap().commit();
        edit(&editor, 2);
        let closing = home.clone();
        let try_close = move || {
            drop(closing.close());
        };
        let result = if returning {
            let _wake = worth_query_ops::OpsHome::new(&home)
                .home_work(try_close)
                .unwrap();
            editor
                .history()
                .bookmark(worth_query_host::BookmarkOp::Goto("start"))
                .map(|step| step.unwrap())
        } else {
            let changes = editor.changes().unwrap();
            changes.on_dirty(try_close).unwrap();
            editor.history().undo(&editor.branch_head().unwrap())
        };
        assert!(
            matches!(result, Ok(HistoryStep::Selected { head, .. } | HistoryStep::Moved { head, .. }) if head.head() == saved),
            "{result:?}"
        );
        assert!(home
            .session(editor.principal())
            .is_err_and(|e| e.is_fatal()));
    }
}

#[test]
fn a_truncated_origin_leaves_the_bookmark_governed_by_its_pin() {
    use super::fixture::VIEWER;
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        super::fixture::config().delivery(worth_query_open::DeliveryPolicy {
            recent_steps: 1,
            ..Default::default()
        }),
    );
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let history = &editor;
    let main = editor.current_branch().unwrap();
    edit(&editor, 1);
    let saved = editor.pin().unwrap().commit();
    history
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    let origin = history.history().lines().unwrap()[0].line();
    history.history().checkout(origin).unwrap();
    history
        .history()
        .bookmark(worth_query_host::BookmarkOp::Create("saved"))
        .unwrap();
    history.history().checkout(main).unwrap();
    edit(&editor, 2);
    history
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    assert_eq!(
        history.history().checkout(origin).unwrap(),
        HistoryStep::TruncatedBoundary
    );
    assert_eq!(viewer.history().bookmarks().unwrap().len(), 1);
    assert!(matches!(
        viewer.history().bookmark(worth_query_host::BookmarkOp::Goto("saved")),
        Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized));
    assert!(matches!(
        viewer.history().bookmark(worth_query_host::BookmarkOp::Remove("saved")),
        Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized));
    history
        .history()
        .bookmark(worth_query_host::BookmarkOp::Goto("saved"))
        .unwrap();
    assert_eq!(
        history.history().lines().unwrap().len(),
        1,
        "pruning resumed after publication"
    );
    assert_eq!(editor.pin().unwrap().commit(), saved);
    history
        .history()
        .bookmark(worth_query_host::BookmarkOp::Remove("saved"))
        .unwrap();
    assert!(history.history().bookmarks().unwrap().is_empty());
}

#[test]
fn a_bookmark_return_is_occupied_even_during_its_publication_wake() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        super::fixture::config().delivery(worth_query_open::DeliveryPolicy {
            recent_steps: 1,
            ..Default::default()
        }),
    );
    let actor = principal(&home, "editor", EDITOR);
    let editor = home.session(actor).unwrap();
    let other = home.session(actor).unwrap();
    edit(&editor, 1);
    editor
        .history()
        .bookmark(worth_query_host::BookmarkOp::Create("saved"))
        .unwrap();
    let saved = editor.pin().unwrap().commit();
    let once = AtomicBool::new(true);
    let (send, receive) = std::sync::mpsc::channel();
    let _listen = worth_query_ops::OpsHome::new(&home)
        .home_work(move || {
            if once.swap(false, Ordering::SeqCst) {
                send.send(
                    other
                        .history()
                        .bookmark(worth_query_host::BookmarkOp::Goto("saved")),
                )
                .unwrap();
            }
        })
        .unwrap();
    let outer = editor
        .history()
        .bookmark(worth_query_host::BookmarkOp::Goto("saved"));
    let inner = receive.try_recv().unwrap().unwrap();
    let outer = outer.unwrap();
    assert_ne!(outer, inner);
    assert_eq!(editor.pin().unwrap().commit(), saved);
    assert_eq!(editor.history().lines().unwrap().len(), 2);
}

#[test]
fn a_racing_head_and_close_cannot_refuse_an_already_published_undo() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let (home, editor, racer) = raced_home(&race_clock());
    edit(&editor, 1);
    let expected = editor.pin().unwrap().commit();
    edit(&editor, 2);
    let changes = editor.changes().unwrap();
    let once = AtomicBool::new(true);
    let (send, receive) = std::sync::mpsc::channel();
    let closing = home.clone();
    changes
        .on_dirty(move || {
            if once.swap(false, Ordering::SeqCst) {
                let landed = racer.pin().unwrap().commit();
                edit(&racer, 3);
                send.send((landed, racer.pin().unwrap().commit())).unwrap();
                drop(closing.close());
            }
        })
        .unwrap();

    let result = editor.history().undo(&editor.branch_head().unwrap());
    let (landed, raced) = receive.try_recv().unwrap();
    assert_eq!(landed, expected);
    assert_ne!(raced, expected);
    assert!(home
        .session(editor.principal())
        .is_err_and(|e| e.is_fatal()));
    assert!(
        matches!(result, Ok(HistoryStep::Moved { head, .. }) if head.head() == landed),
        "{result:?}"
    );
}
