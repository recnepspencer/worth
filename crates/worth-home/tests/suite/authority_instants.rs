//! A right is good from its first instant up to, not including, its last.
//! An operation reads the clock when it begins, when it is decided and when
//! it is published, and lands only if the rights it used hold at every one:
//! whichever reading finds them lapsed, nothing of it lands.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_home::{
    DeleteNote, ForkNote, ForkPlan, ForkProtection, Home, HomeConfig, MergeOptions, ReplayActor,
    ReplayAs,
};
use worth_id::{BranchId, EntityId, HomeId, TableId};
use worth_relational::{DelegatedChange, DurabilityPolicy, Error, Tx, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::{Clock, MonotonicInstant, Timestamp, Value};

use super::fixture::{labelled, principal, schema, text, LABEL, SCOPE};

/// The window every right under test is good for.
const FROM: i64 = 10_000_000;
const UNTIL: i64 = 20_000_000;

const GRANTOR: EntityId = principal(1);
const ACTOR: EntityId = principal(2);

const fn grant_id(slot: u64) -> EntityId {
    EntityId::new(TableId::new(95), slot, 0)
}

/// A clock standing at one instant until its `turn`th reading from then on,
/// and at a later one after.
#[derive(Default)]
pub(super) struct Turning {
    at: std::sync::Mutex<(i64, i64)>,
    turn: AtomicUsize,
    readings: AtomicUsize,
}

impl Turning {
    pub(super) fn set(&self, before: i64, after: i64, turn: usize) {
        *self.at.lock().unwrap() = (before, after);
        self.turn.store(turn, Ordering::SeqCst);
        self.readings.store(0, Ordering::SeqCst);
    }

    pub(super) fn readings(&self) -> usize {
        self.readings.load(Ordering::SeqCst)
    }
}

impl Clock for Turning {
    fn monotonic(&self) -> MonotonicInstant {
        MonotonicInstant::from_nanos(0)
    }

    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        let reading = self.readings.fetch_add(1, Ordering::SeqCst);
        let (before, after) = *self.at.lock().unwrap();
        let at = match reading < self.turn.load(Ordering::SeqCst) {
            true => before,
            false => after,
        };
        Ok(Timestamp::from_unix_micros(at))
    }
}

/// Which of the actor's two grants has the window under test; the other
/// never lapses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Windowed {
    Rows,
    Branch,
    /// The row grant, held through a parent good for the same window.
    Delegated,
}

struct World {
    clock: Arc<Turning>,
    home: Home,
    node: EntityId,
    /// A fork of `MAIN` one commit ahead of it, on another row.
    ahead: BranchId,
    /// A fork of `MAIN` with one commit undone.
    undone: BranchId,
    /// What bookmark `held` pins of `MAIN`.
    pin: BranchId,
}

impl World {
    fn new(windowed: Windowed) -> Self {
        let clock = Arc::new(Turning::default());
        let config = HomeConfig::new(HomeId::from_bytes([7; 16]), clock.clone());
        let home = Home::open(RamMedia::new(&RamDisk::new()), schema(), config)
            .unwrap()
            .0;
        let node = labelled(&home, "part", 1);
        let other = labelled(&home, "other", 1);
        home.act(MAIN, |tx| {
            tx.set_principal(GRANTOR, true)?;
            tx.set_principal(ACTOR, true)?;
            grants(windowed)
                .iter()
                .try_for_each(|grant| tx.grant(grant))
        })
        .unwrap();
        home.act(MAIN, |tx| raise(tx, node)).unwrap();
        let fork = |row| {
            let fork = home
                .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
                .unwrap();
            home.act(fork, |tx| raise(tx, row)).unwrap();
            fork
        };
        let (ahead, undone) = (fork(other), fork(node));
        home.undo(&home.expected_head(undone).unwrap(), None)
            .unwrap();
        let pin = home
            .fork(MAIN, history(None), ForkNote::Bookmark("held".into()))
            .unwrap();
        Self {
            clock,
            home,
            node,
            ahead,
            undone,
            pin,
        }
    }
}

/// Windows are closed below and open above, so the windowed grants are good
/// at `FROM` and no longer at `UNTIL`.
fn grants(windowed: Windowed) -> Vec<Grant> {
    let (from, until) = (
        Timestamp::from_unix_micros(FROM),
        Timestamp::from_unix_micros(UNTIL),
    );
    let within = |grant: Grant| grant.starting_at(from).expiring_at(until);
    let rows = Rights::of(&[Ability::Read, Ability::Write]);
    let parent = Grant::allow(grant_id(1), GRANTOR, rows, GrantTarget::Scope(SCOPE));
    let held = Grant::allow(grant_id(2), ACTOR, rows, GrantTarget::Scope(SCOPE));
    let branch = Grant::allow(
        grant_id(3),
        ACTOR,
        Rights::BRANCH_LIFECYCLE,
        GrantTarget::Branch(MAIN),
    );
    match windowed {
        Windowed::Rows => vec![within(held.delegable()), branch],
        Windowed::Branch => vec![held.delegable(), within(branch)],
        Windowed::Delegated => vec![
            within(parent.delegable()),
            within(held.delegable().delegated_from(grant_id(1))),
            branch,
        ],
    }
}

/// Reads `node`'s rank and writes the next one.
fn raise(tx: &mut Tx, node: EntityId) -> Result<(), Error> {
    let seen = tx.get(node, LABEL)?;
    let raised = match seen.as_deref() {
        Some([name, Value::Int(rank)]) => vec![name.clone(), Value::Int(rank + 1)],
        _ => return Err(Error::UnknownEntity(node)),
    };
    tx.put(node, LABEL, raised)
}

fn history(by: Option<EntityId>) -> ForkPlan {
    ForkPlan {
        protection: ForkProtection::HistoryLine,
        by,
        ..DurabilityPolicy::PowerLossDurable.into()
    }
}

type Operation = fn(&World) -> Result<(), Error>;

fn write(world: &World) -> Result<(), Error> {
    let mut tx = world.home.begin(MAIN, Some(ACTOR.into()))?;
    tx.put(world.node, LABEL, vec![text("part"), Value::Int(9)])?;
    world.home.commit(tx).into_result().map(drop)
}

fn read_and_write(world: &World) -> Result<(), Error> {
    let mut tx = world.home.begin(MAIN, Some(ACTOR.into()))?;
    raise(&mut tx, world.node)?;
    world.home.commit(tx).into_result().map(drop)
}

/// The actor hands its row right on.
fn delegate(world: &World) -> Result<(), Error> {
    let until = Timestamp::from_unix_micros(UNTIL);
    let read = Rights::of(&[Ability::Read]);
    let child = Grant::allow(grant_id(9), GRANTOR, read, GrantTarget::Scope(SCOPE))
        .delegated_from(grant_id(2))
        .starting_at(Timestamp::from_unix_micros(FROM))
        .expiring_at(until);
    let mut tx = world.home.begin(MAIN, Some(ACTOR.into()))?;
    tx.govern(DelegatedChange::Delegate(child))?;
    world.home.commit(tx).into_result().map(drop)
}

fn undo(world: &World) -> Result<(), Error> {
    world
        .home
        .undo(&world.home.expected_head(MAIN).unwrap(), Some(ACTOR))
        .map(drop)
}

fn redo(world: &World) -> Result<(), Error> {
    world
        .home
        .expected_head(world.undone)
        .and_then(|head| world.home.redo(&head, &head, Some(ACTOR.into())))
        .map(drop)
}

fn fork(world: &World) -> Result<(), Error> {
    let plan = ForkPlan {
        by: Some(ACTOR),
        ..DurabilityPolicy::PowerLossDurable.into()
    };
    world.home.fork(MAIN, plan, ForkNote::None).map(drop)
}

fn merge(world: &World) -> Result<(), Error> {
    let options = MergeOptions {
        actor: Some(ACTOR),
        ..MergeOptions::default()
    };
    let merged = world.home.merge_branch(MAIN, world.ahead, &options, None);
    merged.map(drop)
}

fn cherry_pick(world: &World) -> Result<(), Error> {
    let commit = world.home.branch(world.ahead)?.head();
    let by = ReplayActor::Principal(ReplayAs {
        actor: ACTOR.into(),
        source: world.ahead,
    });
    let picked = world.home.cherry_pick(MAIN, commit, by, None);
    picked.map(drop)
}

fn delete(world: &World) -> Result<(), Error> {
    let deleted = world
        .home
        .delete_branch(world.ahead, Some(ACTOR), DeleteNote::None);
    deleted.map(drop)
}

fn bookmark(world: &World) -> Result<(), Error> {
    let note = ForkNote::Bookmark("taken".into());
    world.home.fork(MAIN, history(Some(ACTOR)), note).map(drop)
}

/// A line of `MAIN`'s history opened from its bookmark.
fn return_to_bookmark(world: &World) -> Result<(), Error> {
    let note = ForkNote::HistoryLine {
        parent: MAIN,
        forked_at: None,
    };
    let line = world.home.fork(world.pin, history(Some(ACTOR)), note);
    line.map(drop)
}

fn remove_bookmark(world: &World) -> Result<(), Error> {
    let note = DeleteNote::Bookmark("held".into());
    let removed = world.home.delete_branch(world.pin, Some(ACTOR), note);
    removed.map(drop)
}

fn begin_gesture(world: &World) -> Result<(), Error> {
    world.home.begin_gesture(MAIN, Some(ACTOR)).map(drop)
}

const ROWS: &[Windowed] = &[Windowed::Rows, Windowed::Delegated];
const BRANCH: &[Windowed] = &[Windowed::Branch];
const BOTH: &[Windowed] = &[Windowed::Rows, Windowed::Delegated, Windowed::Branch];

/// Each operation beside the grants it cannot do without.
const OPERATIONS: [(&str, Operation, &[Windowed]); 13] = [
    ("write", write, BOTH),
    ("read and write", read_and_write, BOTH),
    ("delegate", delegate, ROWS),
    ("undo", undo, BOTH),
    ("redo", redo, BOTH),
    ("fork", fork, BRANCH),
    ("merge", merge, BOTH),
    ("cherry-pick", cherry_pick, BOTH),
    ("delete", delete, BRANCH),
    ("bookmark", bookmark, BRANCH),
    ("return to bookmark", return_to_bookmark, BRANCH),
    ("remove bookmark", remove_bookmark, BRANCH),
    ("begin gesture", begin_gesture, BRANCH),
];

/// Runs `operation` in a fresh world whose clock turns from `before` to
/// `after` at its `turn`th reading. Answers the outcome, whether anything
/// landed, and how often the clock was read.
fn run(
    (operation, windowed): (Operation, Windowed),
    (before, after, turn): (i64, i64, usize),
) -> (Result<(), Error>, bool, usize) {
    let world = World::new(windowed);
    let start = world.home.last_lsn();
    world.clock.set(before, after, turn);
    let outcome = operation(&world);
    let readings = world.clock.readings();
    (outcome, world.home.last_lsn() != start, readings)
}

#[test]
fn a_right_admits_from_its_first_instant_until_just_before_its_last() {
    for (name, operation, needs) in OPERATIONS {
        for &windowed in needs {
            for (at, live) in [
                (FROM - 1, false),
                (FROM, true),
                (UNTIL - 1, true),
                (UNTIL, false),
            ] {
                let (outcome, landed, _) = run((operation, windowed), (at, at, 0));
                assert_eq!(
                    (outcome.is_ok(), landed),
                    (live, live),
                    "{name} on {windowed:?} at {at}: {outcome:?}"
                );
            }
        }
    }
}

#[test]
fn a_right_lapsing_at_any_clock_reading_of_an_operation_lands_nothing() {
    for (name, operation, needs) in OPERATIONS {
        for &windowed in needs {
            let live = (UNTIL - 1, UNTIL);
            let (outcome, _, readings) = run((operation, windowed), (live.0, live.1, usize::MAX));
            outcome.unwrap();
            assert!(readings >= 2, "{name} is decided, then published");
            for turn in 0..readings {
                let (outcome, landed, _) = run((operation, windowed), (live.0, live.1, turn));
                assert!(
                    outcome.is_err() && !landed,
                    "{name} on {windowed:?} lapsing at reading {turn} of {readings}: {outcome:?}"
                );
            }
        }
    }
}
