//! The plain Ops script: keyed runs, retirement and the effect ledger,
//! Alice's live page under every pace, and schedules on two branches, one
//! of them Bob's.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use worth_query_decl::{EntityRef, WorthAction};
use worth_query_host::{
    Ability, Acted, BranchId, DriverOutcome, EffectPin, EffectState, EntityId, Error, Grant,
    GrantTarget, Home, HomeConfig, Inbound, ManualClock, MissedTicks, RamDisk, RamMedia,
    ReconcileOutcome, Rights, Run, RunKey, Session, Temporal, TickSpan, Timestamp, MAIN,
};

use super::super::effects_and_schedules::{
    enroll, intent, AllTickets, Edit, File, Notify, Ops, Ticket,
};
use super::super::fixture::{clock, rights_on, text, Held, EDITOR as EDIT, HOME, SCOPE};
use super::{flag, same_as_committed, Answer, Op, Trace, ALICE, TICK_MICROS};

const OPS_SESSION: &str = include_str!("../../../../../proofs/quint/host/ops_session.itf.json");

/// The home and everything the script holds open in it.
struct Script {
    clock: Arc<ManualClock>,
    home: Home<Ops>,
    sessions: [Session<Ops>; 3],
    rows: Vec<EntityRef<Ticket>>,
    target: Arc<OnceLock<EntityRef<Ticket>>>,
    grants: [u32; 2],
    watch: Option<Held<Ops, AllTickets>>,
    effects: Vec<u64>,
    claims: BTreeMap<
        i64,
        (
            EffectPin,
            std::sync::mpsc::Sender<DriverOutcome>,
            std::thread::JoinHandle<()>,
        ),
    >,
    pins: BTreeMap<i64, EffectPin>,
    side: Option<BranchId>,
}

/// An Ops home whose `File` schedule sets the target row's `sent` to 1 and
/// whose `Notify` schedule sends an effect; Alice and the editor enrolled,
/// Bob registered with read on `MAIN` alone.
fn open() -> Script {
    let clock = clock();
    let target = Arc::new(OnceLock::<EntityRef<Ticket>>::new());
    let touched = target.clone();
    let config = HomeConfig::new(
        HOME,
        clock.clone(),
        worth_query_host::CursorKey::new([7; 32]),
    );
    let (home, _) = Home::<Ops>::builder(RamMedia::new(&RamDisk::new()), config)
        .on_schedule::<File>(move |w, _| w.set(*touched.get().expect("a target"), Ticket::SENT, 1))
        .on_schedule::<Notify>(|w, occurrence| w.send_effect(intent(occurrence.ordinal())))
        .open()
        .unwrap();
    let alice = enroll(&home, "alice");
    let editor = enroll(&home, "editor");
    let bob = home.governance().register_principal(b"bob").unwrap();
    allow(
        &home,
        bob,
        "bob@main",
        &[Ability::Read],
        GrantTarget::Branch(MAIN),
    );
    let sessions = [alice, bob, editor].map(|who| home.session(who).unwrap());
    Script {
        clock,
        home,
        sessions,
        rows: Vec::new(),
        target,
        grants: [0; 2],
        watch: None,
        effects: Vec::new(),
        claims: BTreeMap::new(),
        pins: BTreeMap::new(),
        side: None,
    }
}

fn allow(home: &Home<Ops>, who: EntityId, label: &str, rights: &[Ability], on: GrantTarget) {
    let governance = home.governance();
    let id = governance.grant_id(label.as_bytes());
    let grant = Grant::allow(id, who, rights_on(on, rights), on);
    governance.grant(&grant).unwrap();
}

fn state(effect: EffectState) -> i64 {
    match effect {
        EffectState::Pending => 0,
        EffectState::InFlight { .. } => 1,
        EffectState::Uncertain => 2,
        EffectState::Completed => 3,
        EffectState::Accepted | EffectState::Failed | EffectState::Cancelled => 9,
    }
}

fn every_second() -> Temporal {
    Temporal::Interval {
        period: TickSpan::new(1_000_000).unwrap(),
        missed: MissedTicks::CollapseToOne,
    }
}

impl Script {
    fn session(&self, who: i64) -> &Session<Ops> {
        &self.sessions[usize::try_from(who).unwrap()]
    }

    fn step(&mut self, op: Op) -> Answer {
        let (a, b, c) = op.args;
        let editor = &self.sessions[2];
        match op.op {
            "advance" => {
                let micros = u64::try_from(a * TICK_MICROS).unwrap();
                self.clock.advance(Duration::from_micros(micros)).unwrap();
                ("ok", 0, 0)
            }
            "insert" => {
                let title = format!("t{}", self.rows.len());
                let sent = u32::try_from(b).unwrap();
                let row = editor
                    .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                        w.insert(Ticket {
                            title: text(&title),
                            sent,
                        })
                    })
                    .and_then(Acted::executed)
                    .unwrap()
                    .0;
                let _ = self.target.set(row);
                self.rows.push(row);
                ("ok", i64::try_from(self.rows.len()).unwrap() - 1, 0)
            }
            "edit" => {
                let (row, sent) = (
                    self.rows[usize::try_from(a).unwrap()],
                    u32::try_from(b).unwrap(),
                );
                editor
                    .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                        w.set(row, Ticket::SENT, sent)
                    })
                    .and_then(Acted::executed)
                    .unwrap();
                ("ok", 0, 0)
            }
            // Alice's grant, as the model counts it, is her standing over the
            // scope's rows: her enrollment's `MAIN` grant reaches them too, so
            // losing it is a live scope deny, and regaining it revokes that.
            "grant" | "revoke" if op.who == ALICE => {
                let governance = self.home.governance();
                let n = self.grants[0];
                let id = governance.grant_id(format!("alice denied {n}").as_bytes());
                if op.op == "revoke" {
                    let rights = Rights::of(&[Ability::Read]);
                    let who = self.sessions[0].principal();
                    governance
                        .grant(&Grant::deny(id, who, rights, GrantTarget::Scope(SCOPE)))
                        .unwrap();
                } else {
                    governance.revoke(GrantTarget::Scope(SCOPE), id).unwrap();
                    self.grants[0] += 1;
                }
                ("ok", 0, 0)
            }
            "grant" => {
                self.grants[1] += 1;
                let governance = self.home.governance();
                let id = governance.grant_id(format!("bob scope {}", self.grants[1]).as_bytes());
                let who = self.sessions[1].principal();
                let grant = Grant::allow(id, who, Rights::of(EDIT), GrantTarget::Scope(SCOPE));
                governance.grant(&grant).unwrap();
                ("ok", 0, 0)
            }
            "revoke" => {
                let governance = self.home.governance();
                let id = governance.grant_id(format!("bob scope {}", self.grants[1]).as_bytes());
                governance.revoke(GrantTarget::Scope(SCOPE), id).unwrap();
                ("ok", 0, 0)
            }
            "watch" => {
                let live = self.sessions[0].live(AllTickets, super::pace(a));
                self.watch = Some(Held::new(live.unwrap()));
                ("ok", 0, 0)
            }
            "poll" => super::poll(self.watch.as_mut().unwrap()),
            "close" => {
                self.watch.take().unwrap().close();
                ("ok", 0, 0)
            }
            "held" => {
                let branch = self.home.fork_environment(editor, "rollout").unwrap();
                editor.branches().switch(branch).unwrap();
                let sent = editor
                    .act::<Notify, _>(Run::Fresh, self.rows[0].id(), None, |w| {
                        w.send_effect(intent(900))
                    })
                    .and_then(Acted::executed)
                    .unwrap();
                self.effects.extend(sent.1.effects());
                editor.branches().switch(MAIN).unwrap();
                ("ok", 0, 0)
            }
            "run" => self.run(op.who, (a, b, c)),
            "retire" => {
                let older = Duration::from_micros(u64::try_from(a * TICK_MICROS).unwrap());
                let retired = self.home.storage().retire_keyed_runs(older).unwrap();
                ("ok", i64::try_from(retired).unwrap(), 0)
            }
            "claim" => {
                let home = self.home.clone();
                let (entered, pin) = std::sync::mpsc::channel();
                let (finish, done) = std::sync::mpsc::channel();
                let done = std::sync::Mutex::new(done);
                let worker = std::thread::spawn(move || {
                    home.effects()
                        .drive_effects(
                            &super::super::effect_dispatch::DuringCall {
                                send: |s: &worth_query_host::Dispatch<'_>| {
                                    entered.send(s.pin()).unwrap();
                                    done.lock()
                                        .unwrap()
                                        .recv_timeout(Duration::from_secs(10))
                                        .unwrap()
                                },
                                poll: |_: &worth_query_host::Probe<'_>| {
                                    panic!("unexpected question")
                                },
                            },
                            1,
                        )
                        .unwrap();
                });
                let pin = pin.recv_timeout(Duration::from_secs(10)).unwrap();
                self.claims.insert(a, (pin, finish, worker));
                ("ok", self.state_of(a), 0)
            }
            "settle" => {
                let (pin, finish, worker) = self.claims.remove(&a).unwrap();
                finish
                    .send(if b == 0 {
                        DriverOutcome::Completed
                    } else {
                        DriverOutcome::Uncertain
                    })
                    .unwrap();
                worker.join().unwrap();
                self.pins.insert(a, pin);
                ("ok", self.state_of(a), 0)
            }
            "reconcile" => self.reconcile(a, b),
            "due" => ("ok", self.due(), 0),
            "define" => self.define(op.who, a),
            "tick" => self.tick(a),
            "branch" => {
                let bob = &self.sessions[1];
                let side = bob.branches().create("side").unwrap();
                let id = bob.principal();
                allow(&self.home, id, "bob@side", EDIT, GrantTarget::Branch(side));
                bob.branches().switch(side).unwrap();
                self.side = Some(side);
                ("ok", 0, 0)
            }
            other => panic!("the ops script has no `{other}`"),
        }
    }

    fn effect(&self, slot: i64) -> u64 {
        self.effects[usize::try_from(slot).unwrap()]
    }

    fn state_of(&self, slot: i64) -> i64 {
        state(
            self.home
                .effects()
                .effect(self.effect(slot))
                .unwrap()
                .state(),
        )
    }

    fn due(&self) -> i64 {
        i64::try_from(self.home.effects().due_effects(8).unwrap().len()).unwrap()
    }

    /// A keyed `Notify` on row 0 sending `n` effects, its key issued now
    /// (0), unbounded (1) or when the home opened (3).
    fn run(&mut self, who: i64, (raw, mode, n): (i64, i64, i64)) -> Answer {
        let raw = [u8::try_from(raw).unwrap(); 32];
        let key = match mode {
            0 => RunKey::windowed(self.home.clock().unwrap(), raw),
            1 => RunKey::unbounded(raw),
            _ => RunKey::windowed(Timestamp::from_unix_micros(1_000_000), raw),
        };
        let subject = self.rows[0].id();
        let sent = self.session(who).act::<Notify, _>(
            Run::Keyed {
                key,
                request: [9; 32],
            },
            subject,
            None,
            |w| (0..n).try_for_each(|k| w.send_effect(intent(100 + u64::try_from(k).unwrap()))),
        );
        match sent {
            Ok(Acted::Executed((), receipt)) => {
                self.effects.extend(receipt.effects());
                ("executed", n, 0)
            }
            Ok(Acted::Replayed { effects, .. }) => {
                let first = effects.first().map_or(-1, |effect| state(effect.state()));
                ("replayed", i64::try_from(effects.len()).unwrap(), first)
            }
            Ok(Acted::Conflict) => ("conflict", 0, 0),
            Err(Error::IdempotencyUnknown { .. }) => ("unknown", 0, 0),
            other => panic!("an unexpected keyed outcome: {other:?}"),
        }
    }

    fn reconcile(&mut self, slot: i64, report: i64) -> Answer {
        let report = match report {
            0 => ReconcileOutcome::Confirmed,
            1 => ReconcileOutcome::StillUncertain,
            _ => ReconcileOutcome::ProvenNotExecuted,
        };
        let answer = self.home.effects().report(self.pins[&slot], report);
        let outcome = match answer.unwrap() {
            Inbound::Recorded(_) => "recorded",
            Inbound::AlreadyRecorded => "already",
            Inbound::RetryBeforeAcceptance => "retry",
            Inbound::ConflictingReport { .. } => "conflicting",
        };
        (outcome, self.state_of(slot), 0)
    }

    /// Slot 0: Alice's `daily` on `MAIN`; 1: the editor's `page` on `MAIN`;
    /// 2: Bob's `daily` on his branch.
    fn define(&mut self, who: i64, slot: i64) -> Answer {
        let subject = self.rows[0].id();
        let session = self.session(who);
        let result = match slot {
            1 => schedule::<Notify>(session, subject, b"page"),
            _ => schedule::<File>(session, subject, b"daily"),
        };
        if slot == 2 {
            assert!(
                matches!(result,Err(Error::Relational(e)) if matches!(*e,worth_relational::Error::EffectPosture { .. }))
            );
            return ("denied", 0, 0);
        }
        result.unwrap();
        ("ok", 0, 0)
    }

    /// Ticks `MAIN` (0) or Bob's branch (1); effects the firings sent take
    /// the next effect slots.
    fn tick(&mut self, branch: i64) -> Answer {
        let branch = if branch == 0 {
            MAIN
        } else {
            self.side.unwrap()
        };
        let fired = self.home.tick_schedules(branch).unwrap();
        let mut sent: Vec<u64> = (self.home.effects().due_effects(8).unwrap().iter())
            .map(|effect| effect.id())
            .filter(|id| !self.effects.contains(id))
            .collect();
        sent.sort_unstable();
        self.effects.extend(sent);
        let refused = fired.iter().filter(|f| f.refused.is_some()).count();
        let count = |n: usize| i64::try_from(n).unwrap();
        ("ok", count(fired.len()), count(refused))
    }
}

fn schedule<A: WorthAction>(
    session: &Session<Ops>,
    subject: EntityId,
    name: &[u8],
) -> Result<(), Error>
where
    Ops: worth_query_decl::Declares<A>,
{
    session
        .act::<A, _>(Run::Fresh, subject, None, |w| {
            w.schedule::<A>(name, every_second())
        })
        .and_then(Acted::executed)
        .map(drop)
}

#[test]
fn a_plain_home_replays_through_the_host_model() {
    let mut trace = Trace::new();
    let mut script_state: Option<Script> = None;
    for step in super::scripts::ops() {
        let answer = match step.op {
            "open" => {
                script_state = Some(open());
                ("ok", flag(false), 0)
            }
            _ => script_state.as_mut().unwrap().step(step),
        };
        trace.push(step, answer);
    }
    same_as_committed("ops_session.itf.json", OPS_SESSION, &trace.render());
}
