//! Bookmarks under a racing writer: removing a bookmark never destroys
//! one recreated under its name meanwhile, and listing bookmarks or lines
//! while another session removes one reads one consistent root. Each race
//! is forced at a fixed clock reading inside the operation under test, so
//! it interleaves the same way on every run.

use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, ThreadId};

use worth_query_host::{
    Acted, Clock, Error, HistoryStep, Home, ManualClock, RamDisk, RamMedia, Run, Session, Timestamp,
};
use worth_value::MonotonicInstant;

use super::fixture::{open_on, part, principal, Cad, Edit, EDITOR};

type Race = Box<dyn FnOnce() + Send>;

/// A clock that, armed, runs a racing operation to completion on another
/// thread at the arming thread's `nth` wall reading.
pub(super) struct RaceClock {
    time: ManualClock,
    reads: std::sync::atomic::AtomicUsize,
    armed: Mutex<Option<(ThreadId, usize, Race)>>,
}

impl RaceClock {
    pub(super) fn reads(&self) -> usize {
        self.reads.load(std::sync::atomic::Ordering::Relaxed)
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
        self.reads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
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
        reads: Default::default(),
    })
}

fn edit(session: &Session<Cad>, y: i64) {
    let (bolt, _) = session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.insert(part("bolt", 0, y))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(session.pin().unwrap().view(bolt).unwrap().y, y);
}

#[test]
fn removing_a_bookmark_spares_one_recreated_under_its_name_meanwhile() {
    let clock = race_clock();
    let (_home, tested, racing) = raced_home(&clock);
    edit(&tested, 1);
    tested.history().bookmark("mark").unwrap();
    edit(&tested, 2);
    let recreated = tested.pin().unwrap().commit();
    // Once `tested` has read the bookmark, the racing session removes it
    // and bookmarks the new head under the same name.
    clock.arm(0, move || {
        racing.history().remove_bookmark("mark").unwrap();
        racing.history().bookmark("mark").unwrap();
    });
    let removed = tested.history().remove_bookmark("mark");
    assert!(clock.ran(), "the race interleaved");
    assert!(
        matches!(removed, Err(Error::UnknownBookmark)),
        "{removed:?}"
    );
    let marks = tested.history().bookmarks().unwrap();
    assert_eq!(marks.len(), 1, "the recreated bookmark survives");
    assert_eq!(marks[0].commit(), recreated);
    let HistoryStep::At { head, .. } = tested.history().goto_bookmark("mark").unwrap() else {
        panic!("the recreated bookmark's pin still stands")
    };
    assert_eq!(head, recreated);
}

#[test]
fn listing_bookmarks_and_lines_while_they_are_removed_reads_one_consistent_root() {
    const MARKS: usize = 40;
    let (_home, tested, racing) = raced_home(&race_clock());
    for mark in 0..MARKS {
        tested.history().bookmark(&format!("mark-{mark}")).unwrap();
    }
    let lines = tested.history().lines().unwrap().len();
    let remover = thread::spawn(move || {
        for mark in 0..MARKS {
            racing
                .history()
                .remove_bookmark(&format!("mark-{mark}"))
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
