//! Taking a bookmark, returning to one, removing one and opening a gesture
//! each need the right to write on the session's line. The right is asked
//! for where the change lands, not only at the front door: whichever
//! reading of the clock finds it lapsed, the operation is refused and the
//! home is as it was.

use std::sync::Arc;
use std::time::Duration;

use worth_query_decl::{Ability, Timestamp};
use worth_query_host::{Error, Grant, GrantTarget, Home, Session, MAIN};
use worth_query_open::{RamDisk, RamMedia};

use super::bookmark_races::{race_clock, RaceClock};
use super::fixture::{config_at, grant, open_on, principal, rights_on, Cad, EDITOR, SCOPE};

struct World {
    clock: Arc<RaceClock>,
    _home: Home<Cad>,
    /// Holds its right to write on `MAIN` for one second more.
    lapsing: Session<Cad>,
    /// Holds the same right for good.
    lasting: Session<Cad>,
}

impl World {
    fn new() -> Self {
        let clock = race_clock();
        let config = config_at(Arc::<RaceClock>::clone(&clock));
        let home = open_on(RamMedia::new(&RamDisk::new()), config);
        let lasting = home.session(principal(&home, "lasting", EDITOR)).unwrap();
        let who = home
            .govern(|tx| tx.set_principal(b"lapsing", true))
            .unwrap()
            .0;
        grant(&home, ("rows", who), EDITOR, GrantTarget::Scope(SCOPE));
        let branch = GrantTarget::Branch(MAIN);
        // Reading stays; only the right to write lapses.
        grant(&home, ("look", who), &[Ability::Read], branch);
        let write = Grant::allow(
            worth_query_host::grant_named(b"write"),
            who,
            rights_on(branch, &[Ability::Write]),
            branch,
        );
        let until = Timestamp::from_unix_micros(2_000_000);
        home.govern(|tx| tx.grant(&write.expiring_at(until)))
            .unwrap();
        lasting
            .history()
            .bookmark(worth_query_host::BookmarkOp::Create("held"))
            .map(drop)
            .unwrap();
        let lapsing = home.session(who).unwrap();
        Self {
            clock,
            _home: home,
            lapsing,
            lasting,
        }
    }

    /// Every branch of the home, what names it, and whether a gesture is
    /// open over `MAIN`.
    fn state(&self) -> (Vec<String>, Vec<String>, bool) {
        let history = &self.lasting;
        let marks = history.history().bookmarks().unwrap();
        let lines = history.history().lines().unwrap();
        let probe = self.lasting.begin_gesture();
        let open = match probe.map(|gesture| gesture.cancel()) {
            Ok(cancelled) => {
                cancelled.unwrap();
                false
            }
            Err(ref err) if matches!(worth_query_runtime::error_inner(err), worth_query_runtime::ErrorInner::Relational(refusal) if matches!(**refusal, worth_relational::Error::GestureActive(_))) => {
                true
            }
            Err(other) => panic!("{other:?}"),
        };
        let names = marks.iter().map(|mark| mark.name().to_owned()).collect();
        let lines = lines.iter().map(|line| format!("{line:?}")).collect();
        (names, lines, open)
    }
}

type Operation = fn(&Session<Cad>) -> Result<(), Error>;

const OPERATIONS: [(&str, Operation); 4] = [
    ("bookmark", |session| {
        session
            .history()
            .bookmark(worth_query_host::BookmarkOp::Create("taken"))
            .map(drop)
    }),
    ("return to a bookmark", |session| {
        session
            .history()
            .bookmark(worth_query_host::BookmarkOp::Goto("held"))
            .map(drop)
    }),
    ("remove a bookmark", |session| {
        session
            .history()
            .bookmark(worth_query_host::BookmarkOp::Remove("held"))
            .map(drop)
    }),
    ("begin a gesture", |session| {
        // Left open, so that one which opened is seen.
        session.begin_gesture().map(std::mem::forget)
    }),
];

#[test]
fn a_right_to_write_that_lapses_during_a_history_operation_lands_nothing() {
    for (name, operation) in OPERATIONS {
        let mut lapsed = 0;
        loop {
            let world = World::new();
            let before = world.state();
            let clock = Arc::clone(&world.clock);
            world
                .clock
                .arm(lapsed, move || clock.advance(Duration::from_secs(1)));
            let outcome = operation(&world.lapsing);
            if !world.clock.ran() {
                outcome.unwrap();
                assert_ne!(world.state(), before, "{name} lands while the right holds");
                break;
            }
            assert!(
                matches!(outcome, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
                "{name} with the right gone at reading {lapsed}: {outcome:?}"
            );
            assert_eq!(world.state(), before, "{name} lapsing at {lapsed}");
            lapsed += 1;
        }
        assert!(lapsed >= 2, "{name} is asked for, then published");
    }
}
