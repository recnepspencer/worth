//! Real operator transitions, including a handler suspended across pause.
use super::super::effect_dispatch::DuringCall;
use super::super::effects_and_schedules::{
    ops, ticket, Notify, NotifyScheduleMode, Ops, OpsHooks, OpsNotifyOp, ScheduleActionKind,
    SendEffect, TemporalSpec,
};
use super::super::fixture::{clock, text};
use super::{flag, op, same_as_committed, Trace};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Barrier, Mutex,
};
use std::time::Duration;
use worth_query_host::{Home, HomeId, Tick, MAIN};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::EffectState;
use worth_query_ops::{
    Dispatch, DriverOutcome, EffectPosture, Probe,
    SchedulePosture::{Paused, Running},
    Temporal,
};

fn observe(trace: &mut Trace, home: &Home<Ops>, event: &'static str, fired: usize, sent: usize) {
    let values = (
        flag(
            worth_query_ops::OpsHome::new(home)
                .schedule_posture()
                .unwrap()
                == Running,
        ),
        flag(
            worth_query_ops::OpsHome::new(home)
                .effect_posture()
                .unwrap()
                .admits(7),
        ),
        flag(
            worth_query_ops::OpsHome::new(home)
                .next_wake(MAIN)
                .unwrap()
                .is_some(),
        ),
    );
    let outcome = if event == "finish" { "conflict" } else { "ok" };
    trace.push(
        op(event, 0, values),
        (outcome, fired.try_into().unwrap(), sent.try_into().unwrap()),
    );
}

#[test]
fn replay_preview_requires_separate_schedule_and_provider_opt_in() {
    let clock = clock();
    let (source, session, _) = ops(&clock);
    let _subject = ticket(&session);
    let (_, receipt) = session
        .observe_publication(|session| {
            session.act(SendEffect {
                ops: worth_query_decl::BoundedVec::new(vec![
                    OpsNotifyOp::SendOpsEffect { operation: 90 },
                    OpsNotifyOp::DefineSchedule {
                        kind: ScheduleActionKind::Notify,
                        name: text("reminder"),
                        temporal: TemporalSpec::from_temporal(Temporal::AtOrAfter(Tick::new(
                            2_000_000,
                        ))),
                    },
                ])
                .unwrap(),
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    let inherited = receipt.effects()[0];
    assert!(worth_query_ops::OpsHome::new(&source)
        .tick_schedules(MAIN)
        .unwrap()
        .is_empty());
    clock.advance(Duration::from_secs(1)).unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&source)
            .schedule_posture()
            .unwrap(),
        Running
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&source)
            .effect_posture()
            .unwrap(),
        EffectPosture::Live
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&source)
            .next_wake(MAIN)
            .unwrap(),
        Some(Tick::new(2_000_000))
    );
    let disk = RamDisk::new();
    let config = HomeConfig::new(HomeId::from_bytes([73; 16]), clock, CursorKey::new([9; 32]));
    let (preview, _) = worth_query_ops::OpsHome::new(&source)
        .environment_fork(RamMedia::new(&disk), config.clone())
        .unwrap();
    let mut trace = Trace::new();
    assert_eq!(
        worth_query_ops::OpsHome::new(&preview)
            .schedule_posture()
            .unwrap(),
        Paused
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&preview)
            .next_wake(MAIN)
            .unwrap(),
        None
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&preview)
            .effect_posture()
            .unwrap(),
        EffectPosture::Inert
    );
    observe(&mut trace, &preview, "seed", 0, 0);
    let paused = worth_query_ops::OpsHome::new(&preview)
        .tick_schedules(MAIN)
        .unwrap();
    assert!(paused.is_empty());
    observe(&mut trace, &preview, "tick", paused.len(), 0);
    drop(preview);
    disk.crash();

    let gate = Arc::new(Barrier::new(2));
    let calls = Arc::new(AtomicUsize::new(0));
    let hooks = OpsHooks {
        notify_schedule: Arc::new(Mutex::new(NotifyScheduleMode::SendIntentThenBarrierOnce {
            calls: calls.clone(),
            gate: gate.clone(),
        })),
        ..OpsHooks::default()
    };
    let (preview, _) = worth_query_open::HomeBuilder::<Ops>::new(RamMedia::new(&disk), config)
        .provide(hooks)
        .bind_schedule::<Notify>()
        .open()
        .unwrap();
    observe(&mut trace, &preview, "restart", 0, 0);
    let resume = worth_query_ops::OpsHome::new(&preview)
        .set_schedule_posture(Running)
        .unwrap();
    observe(&mut trace, &preview, "resume", 0, 0);
    let pause = std::thread::scope(|scope| {
        let attempt = scope.spawn(|| worth_query_ops::OpsHome::new(&preview).tick_schedules(MAIN));
        gate.wait();
        observe(&mut trace, &preview, "begin", 0, 0);
        let pause = worth_query_ops::OpsHome::new(&preview)
            .set_schedule_posture(Paused)
            .unwrap();
        observe(&mut trace, &preview, "pause", 0, 0);
        gate.wait();
        let error = attempt.join().unwrap().unwrap_err();
        assert!(error.is_conflict(), "{error:?}");
        observe(&mut trace, &preview, "finish", 0, 0);
        pause
    });
    assert!(pause.lsn() > resume.lsn());
    let again = worth_query_ops::OpsHome::new(&preview)
        .set_schedule_posture(Running)
        .unwrap();
    observe(&mut trace, &preview, "resume", 0, 0);
    let fired = worth_query_ops::OpsHome::new(&preview)
        .tick_schedules(MAIN)
        .unwrap();
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0].occurrence.ordinal(), 1);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    observe(&mut trace, &preview, "tick", fired.len(), 0);
    let stop = worth_query_ops::OpsHome::new(&preview)
        .set_schedule_posture(Paused)
        .unwrap();
    assert!(pause.lsn() < again.lsn() && again.lsn() < fired[0].receipt.lsn());
    assert!(fired[0].receipt.lsn() < stop.lsn());
    observe(&mut trace, &preview, "pause", 0, 0);

    let ledger = &preview;
    let local = fired[0].receipt.effects()[0];
    assert_eq!(
        worth_query_ops::OpsHome::new(ledger)
            .effect(local)
            .unwrap()
            .state(),
        EffectState::Pending
    );
    let sends = AtomicUsize::new(0);
    let provider = DuringCall {
        send: |d: &Dispatch<'_>| {
            assert_eq!(d.pin().effect(), local);
            sends.fetch_add(1, Ordering::SeqCst);
            DriverOutcome::Completed
        },
        poll: |_: &Probe<'_>| panic!("no uncertain effects"),
    };
    let held = worth_query_ops::OpsHome::new(ledger)
        .drive_effects(&provider, 8)
        .unwrap();
    assert_eq!(sends.load(Ordering::SeqCst), 0);
    observe(&mut trace, &preview, "claim", 0, held.dispatched);
    worth_query_ops::OpsHome::new(ledger)
        .set_effect_posture(EffectPosture::Scoped([7].into()))
        .unwrap();
    observe(&mut trace, &preview, "enable", 0, 0);
    let sent = worth_query_ops::OpsHome::new(ledger)
        .drive_effects(&provider, 8)
        .unwrap();
    assert_eq!(sends.load(Ordering::SeqCst), 1);
    assert!(!worth_query_ops::OpsHome::new(ledger)
        .effect(inherited)
        .unwrap()
        .is_dispatchable());
    observe(&mut trace, &preview, "claim", 0, sent.dispatched);
    worth_query_ops::OpsHome::new(&preview)
        .checkpoint()
        .unwrap();
    preview.close().unwrap();
    same_as_committed(
        "fork_schedules.itf.json",
        include_str!("../../../../../proofs/quint/host/fork_schedules.itf.json"),
        &trace.render(),
    );
}
