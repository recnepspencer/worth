//! The plain Ops script: keyed runs, retirement and the effect ledger,
//! Alice's live page under every pace, and schedules on two branches, one
//! of them Bob's.

use worth_query_ops::EffectState;
mod claims;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use worth_query_decl::{Ability, EntityId, EntityRef, Rights, Timestamp};
use worth_query_host::{
    BranchId, Error, Grant, GrantTarget, Home, IdempotencyKey, Session, TickSpan, MAIN,
};
use worth_query_open::{HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::{DriverOutcome, EffectPin, Inbound, MissedTicks, ReconcileOutcome, Temporal};

use super::super::effects_and_schedules::{
    enroll, AllTickets, Edit, File, FileScheduleMode, Notify, Ops, OpsEditOp, OpsHooks,
    OpsNotifyOp, ScheduleActionKind, SendEffect, TemporalSpec, Ticket,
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
    publications: BTreeMap<(i64, BranchId, [u8; 32]), Vec<u64>>,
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
    let hooks = OpsHooks {
        file_schedule: Arc::new(Mutex::new(FileScheduleMode::SetTargetSent {
            target: target.clone(),
            use_ordinal: false,
        })),
        ..OpsHooks::default()
    };
    let config = HomeConfig::new(
        HOME,
        clock.clone(),
        worth_query_open::CursorKey::new([7; 32]),
    );
    let (home, _) =
        worth_query_open::HomeBuilder::<Ops>::new(RamMedia::new(&RamDisk::new()), config)
            .provide(hooks)
            .bind_schedule::<File>()
            .bind_schedule::<Notify>()
            .open()
            .unwrap();
    let alice = enroll(&home, "alice");
    let editor = enroll(&home, "editor");
    let bob = home.govern(|tx| tx.set_principal(b"bob", true)).unwrap().0;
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
        publications: BTreeMap::new(),
        claims: BTreeMap::new(),
        pins: BTreeMap::new(),
        side: None,
    }
}

fn allow(home: &Home<Ops>, who: EntityId, label: &str, rights: &[Ability], on: GrantTarget) {
    let id = worth_query_host::grant_named(label.as_bytes());
    let grant = Grant::allow(id, who, rights_on(on, rights), on);
    home.govern(|tx| tx.grant(&grant)).unwrap();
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
                    .act(Edit::one(OpsEditOp::InsertTicket {
                        title: text(&title),
                        sent,
                    }))
                    .unwrap()
                    .tickets[0];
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
                    .act(Edit::one(OpsEditOp::SetTicketSent { ticket: row, sent }))
                    .unwrap();
                ("ok", 0, 0)
            }
            // Alice's grant, as the model counts it, is her standing over the
            // scope's rows: her enrollment's `MAIN` grant reaches them too, so
            // losing it is a live scope deny, and regaining it revokes that.
            "grant" | "revoke" if op.who == ALICE => {
                let n = self.grants[0];
                let id = worth_query_host::grant_named(format!("alice denied {n}").as_bytes());
                if op.op == "revoke" {
                    let rights = Rights::of(&[Ability::Read]);
                    let who = self.sessions[0].principal();
                    self.home
                        .govern(|tx| {
                            tx.grant(&Grant::deny(id, who, rights, GrantTarget::Scope(SCOPE)))
                        })
                        .unwrap();
                } else {
                    self.home
                        .govern(|tx| tx.revoke(GrantTarget::Scope(SCOPE), id))
                        .unwrap();
                    self.grants[0] += 1;
                }
                ("ok", 0, 0)
            }
            "grant" => {
                self.grants[1] += 1;
                let id = worth_query_host::grant_named(
                    format!("bob scope {}", self.grants[1]).as_bytes(),
                );
                let who = self.sessions[1].principal();
                let grant = Grant::allow(id, who, Rights::of(EDIT), GrantTarget::Scope(SCOPE));
                self.home.govern(|tx| tx.grant(&grant)).unwrap();
                ("ok", 0, 0)
            }
            "revoke" => {
                let id = worth_query_host::grant_named(
                    format!("bob scope {}", self.grants[1]).as_bytes(),
                );
                self.home
                    .govern(|tx| tx.revoke(GrantTarget::Scope(SCOPE), id))
                    .unwrap();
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
                let branch = worth_query_ops::OpsHome::new(&self.home)
                    .fork_environment(editor, "rollout")
                    .unwrap();
                editor.branches().switch(branch).unwrap();
                let (_, sent) = editor
                    .observe_publication(|s| {
                        s.act(SendEffect::one(OpsNotifyOp::SendOpsEffect {
                            operation: 900,
                        }))
                    })
                    .unwrap();
                self.effects.extend(sent.unwrap().effects());
                editor.branches().switch(MAIN).unwrap();
                ("ok", 0, 0)
            }
            "run" => self.run(op.who, (a, b, c)),
            "retire" => {
                let older = Duration::from_micros(u64::try_from(a * TICK_MICROS).unwrap());
                let retired = worth_query_ops::OpsHome::new(&self.home)
                    .retire_keyed_runs(older)
                    .unwrap();
                ("ok", i64::try_from(retired).unwrap(), 0)
            }
            "claim" => self.claim(a),
            "settle" => self.settle(a, b),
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
            worth_query_ops::OpsHome::new(&self.home)
                .effect(self.effect(slot))
                .unwrap()
                .state(),
        )
    }

    fn due(&self) -> i64 {
        i64::try_from(
            worth_query_ops::OpsHome::new(&self.home)
                .due_effects(8)
                .unwrap()
                .len(),
        )
        .unwrap()
    }

    /// A keyed `Notify` on row 0 sending `n` effects, its key issued now
    /// (0), unbounded (1) or when the home opened (3).
    fn run(&mut self, who: i64, (raw, mode, n): (i64, i64, i64)) -> Answer {
        let raw = [u8::try_from(raw).unwrap(); 32];
        let key = match mode {
            0 => IdempotencyKey::windowed(self.home.clock().unwrap(), raw),
            1 => IdempotencyKey::unbounded(raw),
            _ => IdempotencyKey::windowed(Timestamp::from_unix_micros(1_000_000), raw),
        };
        let address = (who, self.session(who).current_branch().unwrap(), raw);
        let sent = self.session(who).observe_publication(|s| {
            s.act_keyed(
                key,
                SendEffect {
                    ops: worth_query_decl::BoundedVec::new(
                        (0..n)
                            .map(|k| OpsNotifyOp::SendOpsEffect {
                                operation: 100 + u64::try_from(k).unwrap(),
                            })
                            .collect(),
                    )
                    .unwrap(),
                },
            )
        });
        match sent {
            Ok((_, Some(receipt))) => {
                self.publications
                    .insert(address, receipt.effects().to_vec());
                self.effects.extend(receipt.effects());
                ("executed", n, 0)
            }
            Ok((_, None)) => {
                let effects = &self.publications[&address];
                let first = effects.first().map_or(-1, |id| {
                    state(
                        worth_query_ops::OpsHome::new(&self.home)
                            .effect(*id)
                            .unwrap()
                            .state(),
                    )
                });
                ("replayed", i64::try_from(effects.len()).unwrap(), first)
            }
            Err(worth_query_host::Refused::IdempotencyConflict {}) => ("conflict", 0, 0),
            Err(ref e) if e.code() == "HOST_IDEMPOTENCY_UNKNOWN" => ("unknown", 0, 0),
            other => panic!("an unexpected keyed outcome: {other:?}"),
        }
    }

    fn reconcile(&mut self, slot: i64, report: i64) -> Answer {
        let report = match report {
            0 => ReconcileOutcome::Confirmed,
            1 => ReconcileOutcome::StillUncertain,
            _ => ReconcileOutcome::ProvenNotExecuted,
        };
        let answer =
            worth_query_ops::OpsHome::new(&self.home).report_effect(self.pins[&slot], report);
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
        let session = self.session(who);
        let result = match slot {
            1 => schedule(session, ScheduleActionKind::Notify, "page"),
            _ => schedule(session, ScheduleActionKind::File, "daily"),
        };
        if slot == 2 {
            assert!(matches!(result,Err(ref __e) if __e.code() == "REL_EFFECT_POSTURE"));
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
        let fired = worth_query_ops::OpsHome::new(&self.home)
            .tick_schedules(branch)
            .unwrap();
        let mut sent: Vec<u64> = (worth_query_ops::OpsHome::new(&self.home)
            .due_effects(8)
            .unwrap()
            .iter())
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

fn schedule(session: &Session<Ops>, kind: ScheduleActionKind, name: &str) -> Result<(), Error> {
    session
        .act(Edit::one(OpsEditOp::DefineSchedule {
            kind,
            name: text(name),
            temporal: TemporalSpec::from_temporal(every_second()),
        }))
        .map_err(worth_query_host::Error::from)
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
