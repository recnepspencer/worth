//! Executable conformance with the Lean model of gestures and speculation
//! (`proofs/lean/HostSoundness/GestureAndWorkIsolation.lean`): the steps of
//! its `gestureVector` are read from the Lean source and taken by a live
//! home's sessions and gesture handles, and each dispatch is admitted or
//! refused as the model says. `worth-home` replays the same vector below the
//! host, where every branch is named by id: leases, and the steps no handle
//! can take because its gesture is gone, are compared there.

use std::collections::{BTreeMap, BTreeSet};

use worth_query_decl::{Ability, EntityId};
use worth_query_host::{
    Acted, BranchId, CommitId, DurabilityPolicy, Error, ForkGrantCeiling, Grant, GrantTarget, Home,
    Run, Session, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};

use super::effects_and_schedules::{Edit, Ops, OpsEditOp, OpsHooks, OpsNotifyOp, SendEffect};
use super::fixture::{clock, rights_on, text, HOME, OWNER, SCOPE};
use super::lean_vectors::{definition, numbers};

const GESTURES: &str =
    include_str!("../../../../proofs/lean/HostSoundness/GestureAndWorkIsolation.lean");

/// Operation and branch, then the answer, `main`'s head and open gesture,
/// the posture of branches 0 to 4, and how many things have been sent.
const ROW: usize = 11;

const DISPATCH: u64 = 9;
const LEASE: u64 = 10;

/// A host whose branches and commits answer to the model's numbers, which
/// count both in the order they were made.
struct World {
    disk: RamDisk,
    /// Both are gone while the home reopens.
    open: Option<(Home<Ops>, Session<Ops>)>,
    who: EntityId,
    branches: Vec<BranchId>,
    gestures: BTreeMap<u64, Session<Ops>>,
    /// Each commit the model has numbered at `main`'s head, by its number.
    heads: BTreeMap<u64, CommitId>,
    /// The effects the ledger took.
    sent: BTreeSet<u64>,
}

fn home(disk: &RamDisk) -> Home<Ops> {
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
    worth_query_open::HomeBuilder::new(RamMedia::new(disk), config)
        .provide(OpsHooks::default())
        .open()
        .unwrap()
        .0
}

/// Registers the principal that takes every step, owning `main` and its
/// rows.
fn owner(home: &Home<Ops>) -> EntityId {
    let who = home
        .govern(|tx| tx.set_principal(b"owner", true))
        .unwrap()
        .0;
    for (label, target) in [
        ("rows", GrantTarget::Scope(SCOPE)),
        ("main", GrantTarget::Branch(MAIN)),
    ] {
        let id = worth_query_host::grant_named(label.as_bytes());
        home.govern(|tx| tx.grant(&Grant::allow(id, who, rights_on(target, OWNER), target)))
            .unwrap();
    }
    who
}

/// The model's code for what a step answered.
fn refusal(answer: Result<(), Error>) -> u64 {
    match answer {
        Ok(()) => 0,
        // The owner may enter every branch there is, and one that is gone
        // refuses exactly as one it may not enter.
        Err(ref err)
            if matches!(
                worth_query_runtime::error_inner(err),
                worth_query_runtime::ErrorInner::Authz(refused) if matches!(
                    **refused,
                    worth_authz::Error::MissingRight {
                        ability: Ability::Enter,
                        target: GrantTarget::Branch(_),
                        ..
                    }
                )
            ) =>
        {
            1
        }
        Err(ref e) if e.code() == "HOST_SPECULATIVE_EFFECT" => 7,
        Err(ref __e) if __e.code() == "REL_GESTURE_ACTIVE" => 4,
        Err(other) => panic!("the model has no refusal for {other:?}"),
    }
}

impl World {
    fn new() -> Self {
        let disk = RamDisk::new();
        let home = home(&disk);
        let who = owner(&home);
        let session = home.session(who).unwrap();
        let head = session.pin().unwrap().commit();
        Self {
            disk,
            open: Some((home, session)),
            who,
            branches: vec![MAIN],
            gestures: BTreeMap::new(),
            heads: BTreeMap::from([(1, head)]),
            sent: BTreeSet::new(),
        }
    }

    /// The session, standing on the model's branch `b`.
    fn on(&self, b: u64) -> Result<&Session<Ops>, Error> {
        let (_, session) = self.open.as_ref().unwrap();
        session
            .branches()
            .switch(self.branches[usize::try_from(b).unwrap()])?;
        Ok(session)
    }

    /// A new incarnation. A gesture's handle holds its home open, so the
    /// handles go first and cancel what they still can.
    fn reopen(&mut self, clean: bool) {
        self.gestures.clear();
        let (last, session) = self.open.take().unwrap();
        drop(session);
        if clean {
            last.close().unwrap();
        }
        drop(last);
        let home = home(&self.disk);
        let session = home.session(self.who).unwrap();
        self.open = Some((home, session));
    }

    /// Takes step `op` on the model's branch `b`.
    fn step(&mut self, at: usize, op: u64, b: u64) -> Result<(), Error> {
        let insert_op = || {
            Edit::one(OpsEditOp::InsertTicket {
                title: text(&format!("row {at}")),
                sent: 0,
            })
        };
        let name = |b: u64| format!("branch {b}");
        let next = u64::try_from(self.branches.len()).unwrap();
        match op {
            0 | 1 => {
                let durability = match op {
                    0 => DurabilityPolicy::PowerLossDurable,
                    _ => DurabilityPolicy::MemoryOnly,
                };
                let ceiling = ForkGrantCeiling::inherit_all();
                let made = (self.on(b)?.branches()).fork(&name(next), durability, ceiling)?;
                self.branches.push(made);
            }
            2 => {
                let session = self.on(b)?;
                session
                    .act(Run::fresh(insert_op()))
                    .and_then(Acted::executed)?;
            }
            3 => self.on(0)?.branches().delete(&name(b))?,
            4 => {
                let gesture = self.on(b)?.begin_gesture()?;
                assert_eq!(
                    gesture.parent().unwrap(),
                    self.branches[usize::try_from(b).unwrap()]
                );
                self.branches.push(gesture.current_branch().unwrap());
                self.gestures.insert(next, gesture);
            }
            5 => {
                let gesture = &self.gestures[&b];
                gesture
                    .act(Run::fresh(insert_op()))
                    .and_then(Acted::executed)?;
            }
            6 => drop(self.gestures.remove(&b).unwrap().adopt(None)?),
            7 => self.gestures.remove(&b).unwrap().cancel()?,
            8 => self.reopen(b == 1),
            DISPATCH => {
                let (_, committed) = self
                    .on(b)?
                    .act(Run::fresh(SendEffect::one(OpsNotifyOp::SendOpsEffect {
                        operation: u64::try_from(at).unwrap(),
                    })))
                    .and_then(Acted::executed)?;
                self.sent.extend(committed.effects());
            }
            other => panic!("the model has no step {other}"),
        }
        Ok(())
    }

    /// Whether `main`'s head is the commit the model numbers `expected`:
    /// one number, one commit.
    fn stands_at(&mut self, expected: u64) -> bool {
        let head = self.on(0).unwrap().pin().unwrap().commit();
        let first = !self.heads.values().any(|seen| *seen == head);
        let named = *self.heads.entry(expected).or_insert(head);
        named == head && (first || self.heads.values().filter(|seen| **seen == head).count() == 1)
    }
}

/// Whether a handle or a name can take the step: a lease is decided below
/// the host, a handle leaves with its gesture, and `main` has no name.
fn is_expressible(world: &World, op: u64, b: u64, answer: u64) -> bool {
    match op {
        LEASE => false,
        3 => b != 0,
        // A handle's refused adoption cancels its gesture on the way out.
        6 => answer == 0,
        5 | 7 => world.gestures.contains_key(&b),
        _ => true,
    }
}

#[test]
fn every_dispatch_beside_a_gesture_is_decided_as_the_lean_model_decides_it() {
    let vector = numbers(definition(GESTURES, "gestureVector"));
    assert!(!vector.is_empty() && vector.len().is_multiple_of(ROW));
    let mut world = World::new();
    let mut sent = 0;
    for (at, row) in vector.chunks(ROW).enumerate() {
        let [op, b, answer, head, ..] = *row else {
            unreachable!("rows are eleven wide");
        };
        if is_expressible(&world, op, b, answer) {
            assert_eq!(refusal(world.step(at, op, b)), answer, "row {at}: {row:?}");
        } else {
            assert!(op == LEASE || answer != 0, "row {at} is taken: {row:?}");
        }
        sent += usize::from(op == DISPATCH && answer == 0);
        let (home, _) = world.open.as_ref().unwrap();
        assert_eq!(world.sent.len(), sent, "row {at}: {row:?}");
        for &effect in &world.sent {
            worth_query_ops::OpsHome::new(home).effect(effect).unwrap();
        }
        assert!(world.stands_at(head), "row {at}: {row:?}");
    }
    assert!(sent > 0, "some dispatch is admitted");
}
