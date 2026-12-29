//! Provider evidence, reservation races, and durable retry schedules.
mod custody;
mod handoff;
mod policy;
mod resumption_audit;
mod returned_owner;

use super::{
    effect_ledger::{enqueue, intent, provider},
    fixture::{clock, config, label, open, schema},
    gates::{spawn, Gate, Gated, GatedMedia},
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use worth_home::{Dispatch, EffectDriver, Home, Probe};
use worth_relational::{
    DriverOutcome as Sent, EffectDisposition as Status, EffectIntent, EffectPosture, EffectRetry,
    EffectState as State, Inbound, ReconcileOutcome as Answer, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{ManualClock, Timestamp};

pub(super) struct Adapter<S, Q>(pub(super) S, pub(super) Q);
impl<S, Q> EffectDriver for Adapter<S, Q>
where
    S: Fn(&Dispatch<'_>) -> Sent + Send + Sync,
    Q: Fn(&Probe<'_>) -> Answer + Send + Sync,
{
    fn dispatch(&self, s: &Dispatch<'_>, _: &EffectIntent) -> Sent {
        (self.0)(s)
    }
    fn reconcile(&self, q: &Probe<'_>) -> Answer {
        (self.1)(q)
    }
}
fn no_send(_: &Dispatch<'_>) -> Sent {
    panic!("ambiguous operation resent")
}
fn no_probe(_: &Probe<'_>) -> Answer {
    panic!("unexpected question")
}
fn advance_to(clock: &ManualClock, home: &Home, due: Timestamp) {
    let delta = due.unix_micros() - home.clock().unwrap().unix_micros();
    clock
        .advance(Duration::from_micros(delta.try_into().unwrap()))
        .unwrap();
}
pub(super) fn advance(clock: &ManualClock, home: &Home) {
    advance_to(clock, home, home.next_due().unwrap().unwrap())
}

#[test]
fn lost_acceptance_stays_held_across_restarts_and_resumption() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    let id = enqueue(&home, 1);
    let key = intent(1).key(home.home_id());
    let accepted = Mutex::new(Vec::new());
    let dying = Adapter(
        |s: &Dispatch<'_>| {
            accepted
                .lock()
                .unwrap()
                .push((*s.key(), s.attempt().generation()));
            disk.crash();
            panic!("power loss after provider acceptance")
        },
        no_probe,
    );
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
        || home.drive_effects(&dying, 1)
    ))
    .is_err());
    drop(home);
    let mut home = open(&disk, schema(), &clock);
    assert!(matches!(
        home.effect(id).unwrap().state(),
        State::InFlight { .. }
    ));
    let held = Adapter(no_send, |q: &Probe<'_>| {
        assert_eq!((*q.key(), q.through_generation()), (key, 1));
        assert!(q.attempt().fence().is_none());
        Answer::StillUncertain
    });
    assert_eq!(home.drive_effects(&held, 0).unwrap().reconciled, 0);
    for n in 1..=32 {
        assert_eq!(home.drive_effects(&held, 8).unwrap().reconciled, 1);
        let row = home.effect(id).unwrap();
        assert_eq!(
            (row.state(), row.sends(), row.probes()),
            (State::Uncertain, 1, n)
        );
        let due = home.next_due().unwrap();
        assert_eq!(row.next_due(), due);
        if n == 12 {
            home.checkpoint().unwrap();
        }
        drop(home);
        let edited = EffectRetry::new(
            Duration::from_secs(1),
            Duration::from_secs(2),
            1,
            1,
            Duration::from_secs(1),
            Duration::from_secs(2),
        )
        .unwrap();
        home = Home::open(
            RamMedia::new(&disk),
            schema(),
            config(&clock).effect_retry(edited),
        )
        .unwrap()
        .0;
        assert_eq!(home.next_due().unwrap(), due);
        assert_eq!(home.drive_effects(&held, 1).unwrap().reconciled, 0);
        if n < 32 {
            let due = due.unwrap();
            let delay = due.unix_micros() - home.clock().unwrap().unix_micros();
            let cap = (250_000i64 << (n - 1)).min(60_000_000);
            assert!((cap / 2..=cap).contains(&delay));
            advance_to(&clock, &home, due);
        }
    }
    let page = home.dead_letters(None, 2).unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(
        (page[0].id(), page[0].disposition()),
        (id, Status::ProbeExhausted)
    );
    assert!(home.dead_letters(Some(id), 1).unwrap().is_empty());
    assert!(home.dead_letters(None, 0).unwrap().is_empty());
    assert!(home.resume_probe(id, 2).is_err());
    let audit = home.resume_probe(id, 1).unwrap();
    assert_eq!(
        home.effect(audit.effects()[0]).unwrap().state(),
        State::Completed
    );
    assert_eq!(home.drive_effects(&held, 1).unwrap().reconciled, 1);
    assert_eq!(home.effect(id).unwrap().probes(), 1);
    assert!(home.dead_letters(None, 1).unwrap().is_empty());
    assert_eq!(*accepted.lock().unwrap(), [(key, 1)]);
}

#[test]
fn closing_the_attempt_range_twice_after_a_lost_reply_permits_one_delayed_retry() {
    let clock = clock();
    let home = open(&RamDisk::new(), schema(), &clock);
    let id = enqueue(&home, 1);
    let provider = Mutex::new((0, Vec::new()));
    let accept = |generation| {
        let mut state = provider.lock().unwrap();
        if generation <= state.0 {
            return false;
        }
        state.1.push(generation);
        true
    };
    let send = |s: &Dispatch<'_>| {
        assert_eq!(*s.key(), intent(1).key(home.home_id()));
        match s.attempt().generation() {
            1 => Sent::Uncertain,
            n => {
                assert!(accept(n));
                Sent::Completed
            }
        }
    };
    let adapter = Adapter(send, |probe: &Probe<'_>| {
        let mut state = provider.lock().unwrap();
        let lost = state.0 == 0;
        state.0 = state.0.max(probe.through_generation());
        if lost {
            Answer::StillUncertain
        } else {
            Answer::ProvenNotExecuted
        }
    });
    for expected in [State::Uncertain, State::Uncertain, State::Pending] {
        home.drive_effects(&adapter, 1).unwrap();
        assert_eq!(home.effect(id).unwrap().state(), expected);
        assert_eq!(home.drive_effects(&adapter, 1).unwrap(), Default::default());
        advance(&clock, &home);
    }
    assert!(!accept(1));
    assert_eq!(home.drive_effects(&adapter, 8).unwrap().dispatched, 1);
    assert_eq!(provider.lock().unwrap().1, [2]);
    assert_eq!(home.effect(id).unwrap().state(), State::Completed);
}

#[test]
fn renewal_is_strict_at_expiry_and_a_new_probe_fences_old_settlement() {
    for elapsed in [29, 30, 31] {
        let clock = clock();
        let home = open(&RamDisk::new(), schema(), &clock);
        let id = enqueue(&home, 1);
        let worker = Adapter(
            |send: &Dispatch<'_>| {
                assert_eq!(send.attempt().generation(), 1);
                assert!(send.attempt().fence().is_none());
                assert!(send.renew().is_err(), "same deadline");
                clock.advance(Duration::from_secs(elapsed)).unwrap();
                if elapsed < 30 {
                    assert_eq!(send.renew().unwrap().unix_micros(), 60_000_000);
                    assert_eq!(
                        home.drive_effects(&Adapter(no_send, no_probe), 1).unwrap(),
                        Default::default()
                    );
                } else {
                    assert!(send.renew().is_err());
                    let questions = Adapter(no_send, |_: &Probe<'_>| Answer::StillUncertain);
                    assert_eq!(home.drive_effects(&questions, 1).unwrap().reconciled, 1);
                    assert!(send.renew().is_err());
                }
                Sent::Completed
            },
            no_probe,
        );
        home.drive_effects(&worker, 1).unwrap();
        assert_eq!(
            home.effect(id).unwrap().state(),
            if elapsed < 30 {
                State::Completed
            } else {
                State::Uncertain
            }
        );
    }
}

#[test]
fn renewal_sync_past_deadline_never_reports_success() {
    let clock = clock();
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::WalSync, &gate);
    let home = Home::open_shared(media, schema(), config(&clock))
        .unwrap()
        .0;
    enqueue(&home, 1);
    let stalled = gate.clone();
    let drive = home.clone();
    let time = clock.clone();
    let worker = spawn(move || {
        drive.drive_effects(
            &Adapter(
                |send: &Dispatch<'_>| {
                    time.advance(Duration::from_secs(1)).unwrap();
                    stalled.arm();
                    assert!(send.renew().is_err());
                    Sent::Uncertain
                },
                no_probe,
            ),
            1,
        )
    });
    gate.await_parked();
    clock.advance(Duration::from_secs(30)).unwrap();
    gate.release();
    worker.finish("renewal").unwrap();
    assert_eq!(
        home.drive_effects(&Adapter(no_send, |_: &Probe<'_>| Answer::Confirmed), 1)
            .unwrap()
            .reconciled,
        1
    );
}

#[test]
fn completion_during_a_reserved_question_wins_and_conflicts_are_quarantined() {
    let clock = clock();
    let home = open(&RamDisk::new(), schema(), &clock);
    let id = enqueue(&home, 1);
    let pin = custody::dispatch(&home, Sent::Accepted);
    assert_eq!(pin.effect(), id);
    advance(&clock, &home);
    let question = Adapter(no_send, |_: &Probe<'_>| {
        assert_eq!(
            home.drive_effects(&Adapter(no_send, no_probe), 1).unwrap(),
            Default::default()
        );
        assert!(matches!(
            home.report(pin, Answer::Confirmed).unwrap(),
            Inbound::Recorded(_)
        ));
        Answer::ProvenNotExecuted
    });
    home.drive_effects(&question, 1).unwrap();
    assert!(matches!(
        home.report(pin, Answer::ProvenNotExecuted).unwrap(),
        Inbound::ConflictingReport {
            recorded: State::Completed
        }
    ));
    assert_eq!(
        home.dead_letters(None, 1).unwrap()[0].state(),
        State::Completed
    );
    assert_eq!(home.next_due().unwrap(), None);
}

#[test]
fn a_cold_seek_skips_one_hundred_thousand_terminal_rows() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    for batch in 0..100 {
        home.act(MAIN, |tx| {
            label(tx, "batch", 1);
            for i in 0..1000 {
                tx.enqueue_effect(intent(batch * 1000 + i));
            }
            Ok(())
        })
        .unwrap();
        home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    }
    let id = enqueue(&home, 100_001);
    home.checkpoint().unwrap();
    drop(home);
    let home = open(&disk, schema(), &clock);
    home.set_effect_posture(EffectPosture::Scoped([8].into()))
        .unwrap();
    assert_eq!(home.next_due().unwrap(), None);
    home.set_effect_posture(EffectPosture::Live).unwrap();
    let before = home.media_counters();
    assert_eq!(home.due_effects(1).unwrap()[0].id(), id);
    assert_eq!(
        home.drive_effects(&provider(Sent::Completed), 1)
            .unwrap()
            .dispatched,
        1
    );
    let reads = home.media_counters().since(&before).reads;
    assert!(reads < 128, "ledger scan: {reads} media reads");
}
