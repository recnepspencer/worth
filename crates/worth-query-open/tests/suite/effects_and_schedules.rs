//! Durable effects and schedules: an effect commits atomically with the
//! action that sends it and is driven through the home effect ledger; a
//! batch without an external action cannot send one; schedules fire on
//! the home's clock, each firing one commit as its definer, with no
//! sleeping anywhere.

use worth_query_ops::EffectState;
use worth_query_ops::OpsSessionExt;
mod posture;
mod worker;

use std::sync::Arc;
use std::time::Duration;
use worth_query_ops::OpsDraftExt;

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityId, EntityRef, RebacPolicy,
    WorthAction, WorthEntity, WorthQuery,
};
use worth_query_host::{
    Acted, Error, Grant, GrantTarget, Home, Run, Session, SnapshotRead, TickSpan, MAIN,
};
use worth_query_open::{HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::{EffectIntent, EffectPayload, MissedTicks, Temporal};

use super::fixture::{clock, rights_on, text, EDITOR, HOME, SCOPE};

#[derive(WorthEntity)]
#[worth(name = "ops.ticket")]
pub struct Ticket {
    pub title: BoundedString<32>,
    pub sent: u32,
}

#[derive(WorthQuery)]
#[worth(name = "ops.all", from = Ticket, ability = Read, order_by(title))]
pub struct AllTickets;

/// Edits a ticket as no other action declares.
#[derive(WorthAction)]
#[worth(name = "ops.edit", writes(Ticket))]
pub struct Edit {}

#[derive(WorthAction)]
#[worth(name = "ops.notify", writes(Ticket), effect = external)]
pub struct Notify {}

#[derive(WorthAction)]
#[worth(name = "ops.review_notify", basis = reviewed, writes(Ticket), effect = external)]
pub struct ReviewNotify {
    pub ticket: EntityRef<Ticket>,
}

#[derive(WorthAction)]
#[worth(name = "ops.review_edit", basis = reviewed, writes(Ticket))]
pub struct ReviewEdit {}

/// Files a ticket: a pure action.
#[derive(WorthAction)]
#[worth(name = "ops.file", writes(Ticket))]
pub struct File {}

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "ops.effect")]
pub struct OpsEffect {
    pub operation: u64,
    pub body: worth_query_host::RawBytes,
}

impl worth_query_decl::WorthEffect for OpsEffect {
    const DESTINATION: u64 = 7;
    const OPERATION: u64 = 12;
}

impl OpsEffect {
    pub fn to_intent(&self) -> EffectIntent {
        let bytes = worth_query_host::RawBytes::try_new(
            worth_query_decl::encode_column(self).unwrap().into_vec(),
        )
        .unwrap();
        EffectIntent {
            destination: <Self as worth_query_decl::WorthEffect>::DESTINATION,
            operation: <Self as worth_query_decl::WorthEffect>::OPERATION,
            payload: EffectPayload::Inline(bytes),
            max_sends: None,
        }
    }
    pub fn key(&self, home: worth_query_host::HomeId) -> worth_relational::IdempotencyKey {
        self.to_intent().key(home)
    }
}

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "ops.long_effect")]
pub struct LongEffect {
    pub body: worth_query_host::RawBytes,
}

impl worth_query_decl::WorthEffect for LongEffect {
    const DESTINATION: u64 = 7;
    const OPERATION: u64 = 1;
}

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "ops.backlog_effect")]
pub struct BacklogEffect {
    pub slot: u64,
}

impl worth_query_decl::WorthEffect for BacklogEffect {
    const DESTINATION: u64 = 500;
    const OPERATION: u64 = 500;
}

worth_program! {
    pub struct Ops;
    name: "ops.core",
    version: 1,
    entities: [Ticket],
    queries: [AllTickets],
    actions: [Edit, Notify, ReviewNotify, ReviewEdit, File],
    effects: [worker::Notice, OpsEffect, LongEffect, BacklogEffect],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub(super) fn intent(operation: u64) -> OpsEffect {
    let body = worth_query_host::RawBytes::try_new(b"page the owner".to_vec()).unwrap();
    OpsEffect { operation, body }
}

pub(super) fn expected_intent(operation: u64) -> EffectIntent {
    let bytes = worth_query_decl::encode_column(&intent(operation)).unwrap();
    EffectIntent {
        destination: <OpsEffect as worth_query_decl::WorthEffect>::DESTINATION,
        operation: <OpsEffect as worth_query_decl::WorthEffect>::OPERATION,
        payload: EffectPayload::Inline(
            worth_query_host::RawBytes::try_new(bytes.into_vec()).unwrap(),
        ),
        max_sends: None,
    }
}

pub(super) fn builder(clock: &Arc<ManualClock>) -> HomeBuilder<Ops> {
    let config = HomeConfig::new(
        HOME,
        clock.clone(),
        worth_query_open::CursorKey::new([7; 32]),
    );
    worth_query_open::HomeBuilder::<Ops>::new(RamMedia::new(&RamDisk::new()), config)
        .bind_schedule::<File>(|w, occurrence| {
            let title = format!("filed #{}", occurrence.ordinal());
            w.insert(Ticket {
                title: text(&title),
                sent: 0,
            })
            .map(|_| ())
        })
        .bind_schedule::<Notify>(|w, occurrence| w.send(&intent(occurrence.ordinal())))
}

/// Registers `name` as an editor of the shared scope and of `MAIN`.
pub(super) fn enroll(home: &Home<Ops>, name: &str) -> EntityId {
    let who = home
        .govern(|tx| tx.set_principal(name.as_bytes(), true))
        .unwrap()
        .0;
    let main = format!("{name}@main");
    for (label, target) in [
        (name, GrantTarget::Scope(SCOPE)),
        (main.as_str(), GrantTarget::Branch(MAIN)),
    ] {
        let id = worth_query_host::grant_named(label.as_bytes());
        home.govern(|tx| tx.grant(&Grant::allow(id, who, rights_on(target, EDITOR), target)))
            .unwrap();
    }
    who
}

pub(super) fn ops(clock: &Arc<ManualClock>) -> (Home<Ops>, Session<Ops>, EntityId) {
    let (home, _) = builder(clock).open().unwrap();
    let who = enroll(&home, "oncall");
    let session = home.session(who).unwrap();
    (home, session, who)
}

pub(super) fn ticket(session: &Session<Ops>) -> EntityRef<Ticket> {
    let row = || Ticket {
        title: text("disk full"),
        sent: 0,
    };
    session
        .act(Run::fresh(session.principal(), Edit {}), |w, _| {
            w.insert(row())
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
}

pub(super) fn tickets(session: &Session<Ops>) -> usize {
    session
        .pin()
        .unwrap()
        .query(AllTickets)
        .unwrap()
        .rows()
        .len()
}

#[test]
fn an_effect_commits_with_its_action_and_is_driven_through_the_ledger() {
    let (home, session, _) = ops(&clock());
    let id = ticket(&session);
    let ledger = &home;
    assert!(worth_query_ops::OpsHome::new(ledger)
        .due_effects(8)
        .unwrap()
        .is_empty());
    // A refused batch enqueues nothing: the effect is part of the commit.
    let refused = session
        .act(Run::fresh(id, Notify {}), |w, _| {
            w.send(&intent(1))?;
            w.set(id, Ticket::SENT, 1)?;
            Err::<(), _>(Error::not_found_entity(id.id()))
        })
        .and_then(Acted::executed)
        .err();
    assert!(
        matches!(refused, Some(ref __e) if __e.category() == worth_query_host::ErrorKind::NotFound)
    );
    assert!(worth_query_ops::OpsHome::new(ledger)
        .due_effects(8)
        .unwrap()
        .is_empty());
    session
        .act(Run::fresh(id, Notify {}), |w, _| {
            w.send(&intent(1))?;
            w.set(id, Ticket::SENT, 1)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(session.pin().unwrap().row(id).unwrap().sent, 1);
    let due = worth_query_ops::OpsHome::new(ledger)
        .due_effects(8)
        .unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].state(), EffectState::Pending);
    assert_eq!(due[0].intent(), &intent(1).to_intent());
    super::effect_dispatch::dispatch_one(ledger, worth_query_ops::DriverOutcome::Completed);
    assert_eq!(
        worth_query_ops::OpsHome::new(ledger)
            .effect(due[0].id())
            .unwrap()
            .state(),
        EffectState::Completed
    );
}

#[test]
fn a_batch_without_an_external_action_cannot_send_an_effect() {
    let (home, session, _) = ops(&clock());
    let id = ticket(&session);
    let head = session.pin().unwrap().commit();
    let bare = session
        .act(Run::fresh(session.principal(), Edit {}), |w, _| {
            w.send(&intent(1))
        })
        .and_then(Acted::executed)
        .err()
        .unwrap();
    assert!(
        matches!(bare, ref e if e.code() == "HOST_UNDECLARED_EFFECT"),
        "{bare}"
    );
    assert_eq!(bare.spec().code, "HOST_UNDECLARED_EFFECT");
    let pure = session
        .act(Run::fresh(id, File {}), |w, _| w.send(&intent(2)))
        .and_then(Acted::executed)
        .err()
        .unwrap();
    assert!(
        matches!(pure, ref e if e.code() == "HOST_UNDECLARED_EFFECT"),
        "{pure}"
    );
    assert_eq!(session.pin().unwrap().commit(), head);
    assert!(worth_query_ops::OpsHome::new(&home)
        .due_effects(8)
        .unwrap()
        .is_empty());
}

#[test]
fn schedules_fire_on_the_home_clock_one_commit_per_occurrence() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let id = ticket(&session);
    let second = TickSpan::new(1_000_000).unwrap();
    let interval = Temporal::Interval {
        period: second,
        missed: MissedTicks::CatchUpAll,
    };
    session
        .act(Run::fresh(id, File {}), |w, _| {
            w.schedule::<File>(b"filing", interval)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(
        worth_query_ops::OpsHome::new(&home)
            .tick_schedules(MAIN)
            .unwrap()
            .is_empty(),
        "nothing is due before its period"
    );
    let wake = worth_query_ops::OpsHome::new(&home)
        .next_wake(MAIN)
        .unwrap()
        .unwrap();
    assert_eq!(wake.get(), 2_000_000);
    clock.advance(Duration::from_secs(3)).unwrap();
    let feed = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .subscribe_transactions()
        .unwrap();
    let fired = worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap();
    let events = feed.poll().unwrap().unwrap();
    assert_eq!(events.len(), 3);
    assert!(events.windows(2).all(|pair| pair[0].lsn < pair[1].lsn));
    assert!(events
        .iter()
        .all(|event| event.actor == Some(session.principal()) && event.commit.is_some()));
    assert_eq!(
        fired.len(),
        3,
        "every missed period fires, each its own commit"
    );
    assert!(fired.iter().all(|f| f.refused.is_none()));
    assert_eq!(tickets(&session), 4);
    assert!(
        worth_query_ops::OpsHome::new(&home)
            .tick_schedules(MAIN)
            .unwrap()
            .is_empty(),
        "an occurrence fires once"
    );
}

#[test]
fn a_firing_runs_as_its_definer_and_sends_effects_atomically() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let id = ticket(&session);
    let every = Temporal::Interval {
        period: TickSpan::new(1_000_000).unwrap(),
        missed: MissedTicks::CollapseToOne,
    };
    session
        .act(Run::fresh(id, Notify {}), |w, _| {
            w.schedule::<Notify>(b"page", every)
        })
        .and_then(Acted::executed)
        .unwrap();
    // The first tick activates the schedule; its first period ends 1s on.
    assert!(worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap()
        .is_empty());
    clock.advance(Duration::from_secs(1)).unwrap();
    let fired = worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap();
    assert_eq!(fired.len(), 1);
    let due = worth_query_ops::OpsHome::new(&home).due_effects(8).unwrap();
    assert_eq!(due.len(), 1, "the firing's effect landed in its commit");
    assert_eq!(
        due[0].intent(),
        &expected_intent(fired[0].occurrence.ordinal())
    );
}

#[test]
fn a_firing_its_definer_may_no_longer_write_is_refused_terminally() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let id = ticket(&session);
    let second = TickSpan::new(1_000_000).unwrap();
    let interval = Temporal::Interval {
        period: second,
        missed: MissedTicks::CollapseToOne,
    };
    session
        .act(Run::fresh(id, File {}), |w, _| {
            w.schedule::<File>(b"filing", interval)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap()
        .is_empty());
    for (label, target) in [
        ("oncall", GrantTarget::Scope(SCOPE)),
        ("oncall@main", GrantTarget::Branch(MAIN)),
    ] {
        home.govern(|tx| tx.revoke(target, worth_query_host::grant_named(label.as_bytes())))
            .unwrap();
    }
    clock.advance(Duration::from_secs(2)).unwrap();
    let fired = worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap();
    assert_eq!(fired.len(), 1);
    assert!(
        fired[0].refused.is_some(),
        "the revoked definer's firing writes nothing"
    );
    assert!(
        worth_query_ops::OpsHome::new(&home)
            .tick_schedules(MAIN)
            .unwrap()
            .is_empty(),
        "the refused occurrence is spent"
    );
    let auditor = enroll(&home, "auditor");
    assert_eq!(
        tickets(&home.session(auditor).unwrap()),
        1,
        "only the first ticket exists"
    );
}

#[test]
fn every_schedule_firing_is_journaled_as_a_commit_of_its_definer() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let id = ticket(&session);
    let interval = Temporal::Interval {
        period: TickSpan::new(1_000).unwrap(),
        missed: MissedTicks::CatchUpAll,
    };
    session
        .act(Run::fresh(id, File {}), |w, _| {
            w.schedule::<File>(b"filing", interval)
        })
        .and_then(Acted::executed)
        .unwrap();
    worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap();
    clock.advance(Duration::from_millis(300)).unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .tick_schedules(MAIN)
            .unwrap()
            .len(),
        300
    );
    // A firing runs as its schedule's definer, so the spine records its
    // account: every page is full while firings remain.
    let mut cursor = None;
    for _ in 0..30 {
        let page = session.commit_log(cursor, 10).unwrap();
        assert_eq!(page.records().len(), 10, "a page of journaled firings");
        cursor = page.next();
        assert!(
            cursor.is_some(),
            "the ticket and the schedule's batch remain"
        );
    }
}
