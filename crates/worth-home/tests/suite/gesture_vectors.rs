//! The Lean gesture model's conformance vector, replayed against
//! production: each step of `GestureAndWorkIsolation.lean`'s
//! `gestureVector` answers as the model answers it, and leaves `main` and
//! every other branch as the model leaves them. Whether an effect may be
//! dispatched is decided above the home; `worth-query-host` replays the same
//! vector for it, and here only admitted dispatches are enqueued.

use std::time::Duration;

use worth_authz::Ability;
use worth_home::{DeleteNote, ForkNote, Home, ReplayActor};
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{DurabilityPolicy, Error, MAIN};
use worth_store::RamDisk;

use super::effect_ledger::intent;
use super::field_merge_vectors::lean_vector;
use super::fixture::{admit, clock, home, labelled, on, open, principal, schema, SCOPE};

const GESTURES: &str =
    include_str!("../../../../proofs/lean/HostSoundness/GestureAndWorkIsolation.lean");

/// Operation and branch, then the answer, `main`'s head and open gesture,
/// the posture of branches 0 to 4, and how many things have been sent.
const ROW: usize = 11;

const DISPATCH: u64 = 9;
const SPECULATIVE_EFFECT: u64 = 7;

/// A home whose branches and commits answer to the model's numbers, which
/// count both in the order they were made.
struct World {
    disk: RamDisk,
    home: Home,
    branches: Vec<BranchId>,
    /// Each commit the model has numbered at `main`'s head, by its number.
    heads: Vec<(u64, CommitId)>,
    actor: EntityId,
    /// Nodes nobody has leased yet.
    leasable: Vec<EntityId>,
    sent: u64,
}

impl World {
    fn new(leases: usize) -> Self {
        let disk = RamDisk::new();
        let home = open(&disk, schema(), &clock());
        let actor = principal(1);
        admit(&home, actor, SCOPE, &[Ability::Read, Ability::Write]);
        let leasable = (0..leases)
            .map(|at| {
                let node = labelled(&home, &format!("leased {at}"), 0);
                home.act(MAIN, |tx| tx.set_principal(node, true)).unwrap();
                node
            })
            .collect();
        Self {
            heads: vec![(1, home.branch(MAIN).unwrap().head())],
            disk,
            home,
            branches: vec![MAIN],
            actor,
            leasable,
            sent: 0,
        }
    }

    /// The branch the model numbers `at`; one past the last was never made.
    fn branch(&self, at: u64) -> BranchId {
        let at = usize::try_from(at).unwrap();
        (self.branches.get(at).copied()).unwrap_or(BranchId::new(1_000))
    }

    fn lease(&mut self, branch: BranchId) -> Result<(), Error> {
        let subject = *self.leasable.last().unwrap();
        let mut tx = self.home.begin(branch, Some(self.actor.into()))?;
        let ttl = Duration::from_secs(60);
        (self.home).acquire_lease(&mut tx, subject, self.actor, None, ttl)?;
        self.home.commit(tx).into_result()?;
        self.leasable.pop();
        self.sent += 1;
        Ok(())
    }

    /// A new incarnation: after a clean close, or with the last one gone
    /// without a word.
    fn reopen(&mut self, clean: bool) {
        if clean {
            self.home.close().unwrap();
        }
        // The disk has one writer: the last incarnation goes first.
        self.home = home();
        self.home = open(&self.disk, schema(), &clock());
    }

    /// Takes step `op` on the model's branch `b`.
    fn step(&mut self, at: usize, op: u64, b: u64) -> Result<(), Error> {
        let branch = self.branch(b);
        match op {
            0 | 1 => {
                let durability = match op {
                    0 => DurabilityPolicy::PowerLossDurable,
                    _ => DurabilityPolicy::MemoryOnly,
                };
                let made = self.home.fork(branch, durability, ForkNote::None)?;
                self.branches.push(made);
            }
            2 | 5 => drop(on(&self.home, branch, &format!("row {at}"))),
            3 => drop(self.home.delete_branch(branch, None, DeleteNote::None)?),
            4 => self.branches.push(self.home.begin_gesture(branch, None)?),
            6 => drop(self.home.adopt_gesture(branch, ReplayActor::System, None)?),
            7 => drop(self.home.cancel_gesture(branch)?),
            8 => self.reopen(b == 1),
            DISPATCH => {
                let row = u64::try_from(at).unwrap();
                self.home.act(branch, |tx| {
                    tx.enqueue_effect(intent(row));
                    Ok(())
                })?;
                self.sent += 1;
            }
            _ => self.lease(branch)?,
        }
        Ok(())
    }

    /// 0 when `branch` is gone, 1 when what it holds is settled, 2 when it
    /// is speculative.
    fn posture(&self, at: u64) -> u64 {
        match self.home.branch(self.branch(at)) {
            Err(Error::UnknownBranch(_)) => 0,
            Err(other) => panic!("the branch does not read: {other:?}"),
            Ok(it) if it.is_gesture() => {
                assert_eq!(it.durability(), DurabilityPolicy::MemoryOnly);
                2
            }
            Ok(it) => 1 + u64::from(it.durability() == DurabilityPolicy::MemoryOnly),
        }
    }

    /// What the model observes, `main`'s head by the number `expected`
    /// gives it: one number, one commit.
    fn observe(&mut self, expected: u64) -> Vec<u64> {
        let main = self.home.branch(MAIN).unwrap();
        let known =
            |(number, commit): &&(u64, CommitId)| *number == expected || *commit == main.head();
        let head = match self.heads.iter().find(known) {
            Some((number, commit)) if *commit == main.head() => *number,
            Some(_) => 0,
            None => {
                self.heads.push((expected, main.head()));
                expected
            }
        };
        let gesture = main.gesture().map_or(0, |open| {
            1 + self.branches.iter().position(|it| *it == open).unwrap()
        });
        let mut seen = vec![head, u64::try_from(gesture).unwrap()];
        seen.extend((0..5).map(|at| self.posture(at)));
        seen.push(self.sent);
        seen
    }
}

/// The model's code for what a step answered.
fn refusal(answer: Result<(), Error>) -> u64 {
    match answer {
        Ok(()) => 0,
        Err(Error::UnknownBranch(_)) => 1,
        Err(Error::UnknownEntity(_)) => 2,
        Err(Error::NotAGesture(_)) => 3,
        Err(Error::GestureActive(_)) => 4,
        Err(Error::HeadMoved { .. }) => 5,
        Err(Error::MainBranch) => 6,
        Err(Error::EffectPosture { .. }) => 8,
        Err(other) => panic!("the model has no refusal for {other:?}"),
    }
}

#[test]
fn every_step_settles_and_sweeps_gestures_as_the_lean_model_does() {
    let vector = lean_vector(GESTURES, "gestureVector");
    assert!(!vector.is_empty() && vector.len().is_multiple_of(ROW));
    let mut world = World::new(vector.len() / ROW);
    for (at, row) in vector.chunks(ROW).enumerate() {
        let [op, b, answer, ref expected @ ..] = *row else {
            unreachable!("rows are eleven wide");
        };
        if op != DISPATCH || answer == 0 {
            let seen = refusal(world.step(at, op, b));
            assert_eq!(seen, answer, "row {at}: {row:?}");
        } else {
            let posture = world.posture(b);
            assert_eq!(posture == 2, answer == SPECULATIVE_EFFECT, "row {at}");
        }
        assert_eq!(world.observe(expected[0]), expected, "row {at}: {row:?}");
    }
}
