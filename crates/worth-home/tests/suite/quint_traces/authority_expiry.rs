//! One principal's delegated right over `main` through its whole life: not
//! begun, good, changed under a request, lapsed while a request is being
//! published, and gone.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_home::{DeleteNote, ForkNote, ForkPlan, ForkProtection, Home, HomeConfig};
use worth_id::{BranchId, CommitId, EntityId, HomeId, TableId};
use worth_relational::{DurabilityPolicy, Error, ObservationRevision, Tx, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::{Timestamp, Value};

use super::super::authority_instants::Turning;
use super::super::fixture::{labelled, principal, schema, text, LABEL, SCOPE};
use super::{int, itf, same_as_committed, string};

const GRANTOR: EntityId = principal(1);
const ACTOR: EntityId = principal(2);

/// Wall time, in microseconds, between two instants of the model.
const INSTANT: i64 = 1_000_000;
/// The model's instant for a proof that never ages.
const NEVER: i64 = 9;
/// Both grants are good from this instant until that one.
const WINDOW: (i64, i64) = (1, 4);

fn instant(at: i64) -> Timestamp {
    Timestamp::from_unix_micros(at * INSTANT)
}

const fn grant_id(slot: u64) -> EntityId {
    EntityId::new(TableId::new(95), slot, 0)
}

fn branch_right(slot: u64, subject: EntityId, (from, until): (i64, i64)) -> Grant {
    let line = GrantTarget::Branch(MAIN);
    Grant::allow(grant_id(slot), subject, Rights::BRANCH_LIFECYCLE, line)
        .starting_at(instant(from))
        .expiring_at(instant(until))
}

fn parent(window: (i64, i64)) -> Grant {
    branch_right(1, GRANTOR, window).delegable()
}

fn child(window: (i64, i64)) -> Grant {
    branch_right(2, ACTOR, window).delegated_from(grant_id(1))
}

fn history(by: Option<EntityId>) -> ForkPlan {
    ForkPlan {
        protection: ForkProtection::HistoryLine,
        by,
        ..DurabilityPolicy::PowerLossDurable.into()
    }
}

/// What the principal asked for and has not been answered.
enum Asked {
    Commit(&'static str, Tx),
    Take,
    Return(BranchId),
    Remove(BranchId),
    Gesture,
}

impl Asked {
    fn kind(&self) -> &'static str {
        match self {
            Self::Commit(kind, _) => kind,
            Self::Take => "take",
            Self::Return(_) => "return",
            Self::Remove(_) => "remove",
            Self::Gesture => "gesture",
        }
    }
}

struct World {
    relied: bool,
    clock: Arc<Turning>,
    home: Home,
    node: EntityId,
    /// What the line showed at each of its commits.
    ranks: BTreeMap<CommitId, i64>,
    states: Vec<Vec<(&'static str, String)>>,
}

impl World {
    fn new() -> Self {
        let clock = Arc::new(Turning::default());
        let config = HomeConfig::new(HomeId::from_bytes([23; 16]), clock.clone());
        let media = RamMedia::new(&RamDisk::new());
        let home = Home::open(media, schema(), config).unwrap().0;
        let node = labelled(&home, "part", 1);
        home.act(MAIN, |tx| {
            tx.set_principal(GRANTOR, true)?;
            tx.set_principal(ACTOR, true)?;
            let rows = GrantTarget::Scope(SCOPE);
            let read_write = Rights::of(&[Ability::Read, Ability::Write]);
            tx.grant(&Grant::allow(grant_id(3), ACTOR, read_write, rows))?;
            tx.grant(&parent(WINDOW))?;
            tx.grant(&child(WINDOW))
        })
        .unwrap();
        let mut world = Self {
            relied: false,
            clock,
            home,
            node,
            ranks: BTreeMap::new(),
            states: Vec::new(),
        };
        world.observe("open", "", NEVER, (false, 0));
        world
    }

    fn govern(&mut self, op: &'static str, edit: impl Fn(&mut Tx) -> Result<(), Error>) {
        self.home.act(MAIN, edit).unwrap();
        self.observe(op, "", NEVER, (false, 0));
    }

    fn tick(&mut self) {
        let at = self.now() + 1;
        self.clock.set(at * INSTANT, at * INSTANT, 0);
        self.observe("tick", "", NEVER, (false, 0));
    }

    /// The system takes the bookmark anew, in place of the one held.
    fn mark(&mut self) {
        if let Some(pin) = self.pin() {
            let note = DeleteNote::Bookmark("mark".into());
            self.home.delete_branch(pin, None, note).unwrap();
        }
        let note = ForkNote::Bookmark("mark".into());
        self.home.fork(MAIN, history(None), note).unwrap();
        self.observe("mark", "", NEVER, (false, 0));
    }

    fn pin(&self) -> Option<BranchId> {
        let mark = self.home.home_records().unwrap().bookmark("mark").unwrap();
        mark.map(|mark| mark.pin())
    }

    fn now(&self) -> i64 {
        self.home.clock().unwrap().unix_micros() / INSTANT
    }

    fn rank(&self, branch: BranchId) -> i64 {
        let mut tx = self.home.begin(branch, None).unwrap();
        match tx.get(self.node, LABEL).unwrap().as_deref() {
            Some([_, Value::Int(rank)]) => *rank,
            other => panic!("a rank, not {other:?}"),
        }
    }

    /// A commit to `branch` that raises the rank it shows now, on a proof
    /// that ages out at `proof`.
    fn ask_commit(&mut self, kind: &'static str, branch: BranchId, proof: i64) -> Asked {
        let rank = self.rank(branch) + 1;
        let mut tx = self.home.begin(branch, Some(ACTOR.into())).unwrap();
        tx.put(self.node, LABEL, vec![text("part"), Value::Int(rank)])
            .unwrap();
        if self.relied && proof != NEVER {
            tx.require_before(instant(proof));
        } else if proof != NEVER {
            let position = Arc::new(ObservationRevision::new("position", ACTOR, 1));
            tx.require_observation(&position, instant(proof)).unwrap();
        }
        self.observe("ask", kind, proof, (false, 0));
        Asked::Commit(kind, tx)
    }

    fn ask_remove(&mut self) -> Asked {
        let pin = self.pin().unwrap();
        self.ask(Asked::Remove(pin))
    }

    fn ask(&mut self, asked: Asked) -> Asked {
        self.observe("ask", asked.kind(), NEVER, (false, 0));
        asked
    }

    /// Answers `asked`: decided now and published `after` instants later.
    fn run(&mut self, asked: Asked, after: i64) -> Result<(), Error> {
        let (kind, now) = (asked.kind(), self.now());
        let turn = match after {
            0 => 0,
            _ => publishing_reading(kind),
        };
        let published = now + after;
        self.clock.set(now * INSTANT, published * INSTANT, turn);
        let answer = self.answer(asked);
        let line = answer
            .as_ref()
            .map_or(0, |line| line.map_or(0, |line| self.rank(line)));
        self.observe("run", kind, NEVER, (answer.is_ok(), line));
        answer.map(drop)
    }

    /// The line a bookmark was returned to, if that was `asked`.
    fn answer(&self, asked: Asked) -> Result<Option<BranchId>, Error> {
        let (home, by) = (&self.home, Some(ACTOR));
        match asked {
            Asked::Commit(_, tx) => home.commit(tx).into_result().map(|_| None),
            Asked::Take => {
                let note = ForkNote::Bookmark("mark".into());
                home.fork(MAIN, history(by), note).map(|_| None)
            }
            Asked::Return(pin) => {
                let note = ForkNote::HistoryLine {
                    parent: MAIN,
                    forked_at: None,
                };
                home.fork(pin, history(by), note).map(Some)
            }
            Asked::Remove(pin) => {
                let note = DeleteNote::Bookmark("mark".into());
                home.delete_branch(pin, by, note).map(|_| None)
            }
            Asked::Gesture => home.begin_gesture(MAIN, by).map(|_| None),
        }
    }

    fn observe(&mut self, op: &'static str, kind: &str, proof: i64, (landed, line): (bool, i64)) {
        let tip = self.rank(MAIN);
        let head = self.home.branch(MAIN).unwrap().head();
        self.ranks.insert(head, tip);
        let mark = self.home.home_records().unwrap().bookmark("mark").unwrap();
        let (named, shows) = mark.map_or((0, 0), |mark| {
            (self.ranks[&mark.commit()], self.rank(mark.pin()))
        });
        self.states.push(vec![
            ("op", string(op)),
            ("kind", string(kind)),
            ("proof", int(proof)),
            ("now", int(self.now())),
            ("landed", landed.to_string()),
            ("tip", int(tip)),
            ("named", int(named)),
            ("shows", int(shows)),
            ("line", int(line)),
        ]);
    }
}

/// The last reading of the clock the request `kind` makes when it lands: the
/// one that judges its publication.
fn publishing_reading(kind: &str) -> usize {
    let mut world = World::new();
    world.mark();
    world.tick();
    let asked = match kind {
        "remove" => world.ask_remove(),
        _ => world.ask_commit("commit", MAIN, NEVER),
    };
    world.clock.set(INSTANT, INSTANT, 0);
    world.answer(asked).unwrap();
    world.clock.readings() - 1
}

#[test]
fn a_request_lands_only_on_a_right_in_force_when_it_is_published() {
    // Replay the same proof expiry independently through the two fences.
    // Either must reject an advance at the last publication sample.
    for relied in [false, true] {
        replay_authority_expiry(relied);
    }
}

fn replay_authority_expiry(relied: bool) {
    let mut world = World::new();
    world.relied = relied;
    let write = |world: &mut World, proof| world.ask_commit("commit", MAIN, proof);
    // Not begun.
    let asked = write(&mut world, NEVER);
    world.run(asked, 0).unwrap_err();
    // The first instant: a bookmark, a commit past it, none on its pin, and
    // a line opened from it.
    world.tick();
    let asked = world.ask(Asked::Take);
    world.run(asked, 0).unwrap();
    let asked = write(&mut world, NEVER);
    world.run(asked, 0).unwrap();
    let pin = world.pin().unwrap();
    let asked = world.ask_commit("commit pin", pin, NEVER);
    assert_eq!(world.run(asked, 0), Err(Error::BranchPinned(pin)));
    let asked = world.ask(Asked::Return(pin));
    world.run(asked, 0).unwrap();
    // A bookmark taken anew under its name outlives a removal of the last.
    let asked = world.ask_remove();
    world.mark();
    world.run(asked, 0).unwrap_err();
    // A proof that ages out while the commit is published.
    let asked = write(&mut world, 2);
    world.run(asked, 1).unwrap_err();
    // The parent shortened under an open commit, then below the child.
    let asked = write(&mut world, NEVER);
    world.govern("shorten parent", |tx| tx.grant(&parent((1, 3))));
    world.run(asked, 0).unwrap_err();
    let asked = write(&mut world, NEVER);
    world.run(asked, 0).unwrap_err();
    world.govern("shorten child", |tx| tx.grant(&child((1, 3))));
    let asked = write(&mut world, NEVER);
    world.run(asked, 0).unwrap();
    // Both grants lapse while the next commit is published.
    let asked = write(&mut world, NEVER);
    world.run(asked, 1).unwrap_err();
    let restore = |tx: &mut Tx| {
        tx.grant(&parent(WINDOW))?;
        tx.grant(&child(WINDOW))
    };
    world.govern("restore", restore);
    // The parent revoked under a removal, then good again.
    let asked = world.ask_remove();
    world.govern("revoke parent", |tx| {
        tx.revoke(GrantTarget::Branch(MAIN), grant_id(1))
    });
    world.run(asked, 0).unwrap_err();
    world.govern("restore", restore);
    let asked = world.ask_remove();
    world.run(asked, 0).unwrap();
    // The last instant, and a removal decided there and published after it.
    let asked = world.ask(Asked::Take);
    world.run(asked, 0).unwrap();
    let asked = write(&mut world, NEVER);
    world.run(asked, 0).unwrap();
    let asked = world.ask(Asked::Gesture);
    world.run(asked, 0).unwrap();
    let asked = world.ask_remove();
    world.run(asked, 1).unwrap_err();
    let asked = world.ask(Asked::Gesture);
    world.run(asked, 0).unwrap_err();
    same_as_committed(
        "conformance/authority_expiry.itf.json",
        include_str!("../../../../../proofs/quint/conformance/authority_expiry.itf.json"),
        &itf(&world.states),
    );
}
