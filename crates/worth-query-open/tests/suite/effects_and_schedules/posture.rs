use super::{
    clock, enroll, text, ticket, Acted, Edit, File, FileScheduleMode, Home, HomeConfig,
    MissedTicks, Ops, OpsEditOp, OpsHooks, RamDisk, RamMedia, Run, ScheduleActionKind, Temporal,
    TemporalSpec, TickSpan, MAIN,
};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Barrier, Mutex,
};
use std::time::Duration;
use worth_query_host::{BranchId, HomeId};
use worth_query_open::CursorKey;
use worth_query_ops::{
    EffectPosture,
    SchedulePosture::{Paused, Running},
};

#[test]
fn paused_forks_preserve_the_parent_frontier_without_reading_cold_definitions() {
    let clock = clock();
    let calls = Arc::new(AtomicUsize::new(0));
    let config = |n| {
        HomeConfig::new(
            HomeId::from_bytes([n; 16]),
            clock.clone(),
            CursorKey::new([7; 32]),
        )
    };
    let open = |disk: &RamDisk, n| {
        let hooks = OpsHooks {
            file_schedule: Arc::new(Mutex::new(FileScheduleMode::Count(calls.clone()))),
            ..OpsHooks::default()
        };
        worth_query_open::HomeBuilder::<Ops>::new(RamMedia::new(disk), config(n))
            .provide(hooks)
            .bind_schedule::<File>()
            .open()
            .unwrap()
            .0
    };
    let parent = open(&RamDisk::new(), 1);
    assert_eq!(
        worth_query_ops::OpsHome::new(&parent)
            .schedule_posture()
            .unwrap(),
        Running
    );
    let session = parent.session(enroll(&parent, "scheduler")).unwrap();
    let _subject = ticket(&session);
    let every = Temporal::Interval {
        period: TickSpan::new(1_000_000).unwrap(),
        missed: MissedTicks::CatchUpAll,
    };
    session
        .act(Run::fresh(Edit::one(OpsEditOp::DefineSchedule {
            kind: ScheduleActionKind::File,
            name: text("daily"),
            temporal: TemporalSpec::from_temporal(every),
        })))
        .and_then(Acted::executed)
        .unwrap();
    assert!(worth_query_ops::OpsHome::new(&parent)
        .tick_schedules(MAIN)
        .unwrap()
        .is_empty());
    clock.advance(Duration::from_secs(1)).unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&parent)
            .tick_schedules(MAIN)
            .unwrap()[0]
            .occurrence
            .ordinal(),
        1
    );
    clock.advance(Duration::from_secs(1)).unwrap();
    let branch = worth_query_ops::OpsHome::new(&parent)
        .fork_environment(&session, "preview")
        .unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&parent)
            .schedule_posture()
            .unwrap(),
        Running
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&parent)
            .next_wake(branch)
            .unwrap(),
        None
    );
    assert!(worth_query_ops::OpsHome::new(&parent)
        .tick_schedules(branch)
        .unwrap()
        .is_empty());

    let disk = RamDisk::new();
    let (child, _) = worth_query_ops::OpsHome::new(&parent)
        .environment_fork(RamMedia::new(&disk), config(2))
        .unwrap();
    let quiet = |h: &Home<Ops>| {
        assert_eq!(
            worth_query_ops::OpsHome::new(h).schedule_posture().unwrap(),
            Paused
        );
        let before = worth_query_ops::OpsHome::new(h).media_counters();
        assert_eq!(
            worth_query_ops::OpsHome::new(h).next_wake(MAIN).unwrap(),
            None
        );
        assert!(worth_query_ops::OpsHome::new(h)
            .tick_schedules(MAIN)
            .unwrap()
            .is_empty());
        assert_eq!(
            worth_query_ops::OpsHome::new(h).media_counters().reads,
            before.reads
        );
        assert_eq!(
            worth_query_ops::OpsHome::new(h).media_counters().writes,
            before.writes
        );
    };
    quiet(&child);
    assert!(worth_query_ops::OpsHome::new(&child)
        .next_wake(BranchId::new(9999))
        .is_err());
    assert!(worth_query_ops::OpsHome::new(&child)
        .tick_schedules(BranchId::new(9999))
        .is_err());
    worth_query_ops::OpsHome::new(&child)
        .set_effect_posture(EffectPosture::Scoped([7].into()))
        .unwrap();
    worth_query_ops::OpsHome::new(&child).checkpoint().unwrap();
    assert_eq!(child.home_id(), HomeId::from_bytes([2; 16]));
    assert_ne!(child.home_id(), parent.home_id());
    let before_crash = worth_query_ops::OpsHome::new(&child).recovery_epoch();
    drop(child);
    disk.crash();
    let child = open(&disk, 2);
    assert!(
        worth_query_ops::OpsHome::new(&child).recovery_epoch() > before_crash,
        "every reopen begins a later epoch"
    );
    quiet(&child);
    worth_query_ops::OpsHome::new(&child)
        .set_schedule_posture(Running)
        .unwrap();
    let (nested, _) = worth_query_ops::OpsHome::new(&child)
        .environment_fork(RamMedia::new(&RamDisk::new()), config(3))
        .unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&nested)
            .effect_posture()
            .unwrap(),
        EffectPosture::Inert
    );
    quiet(&nested);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let second = worth_query_ops::OpsHome::new(&parent)
        .tick_schedules(MAIN)
        .unwrap();
    assert_eq!(second[0].occurrence.ordinal(), 2);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        worth_query_ops::OpsHome::new(&child)
            .tick_schedules(MAIN)
            .unwrap()[0]
            .occurrence,
        second[0].occurrence
    );
    quiet(&nested);
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    nested.close().unwrap();
    assert!(worth_query_ops::OpsHome::new(&nested)
        .next_wake(MAIN)
        .is_err());
    assert!(worth_query_ops::OpsHome::new(&nested)
        .tick_schedules(MAIN)
        .is_err());
    assert!(worth_query_ops::OpsHome::new(&nested)
        .schedule_posture()
        .is_err());
    assert!(worth_query_ops::OpsHome::new(&nested)
        .set_schedule_posture(Running)
        .is_err());
}

#[test]
fn concurrent_destination_and_schedule_edits_both_survive_restart() {
    let disk = RamDisk::new();
    let config = HomeConfig::new(super::HOME, clock(), CursorKey::new([7; 32]));
    let open = || {
        worth_query_open::HomeBuilder::<Ops>::new(RamMedia::new(&disk), config.clone())
            .provide(OpsHooks::default())
            .open()
            .unwrap()
            .0
    };
    let home = open();
    for n in 1..=16 {
        let posture = if n % 2 == 1 { Paused } else { Running };
        let destinations = EffectPosture::Scoped([n].into());
        let gate = Barrier::new(2);
        std::thread::scope(|scope| {
            let edit = scope.spawn(|| {
                gate.wait();
                worth_query_ops::OpsHome::new(&home)
                    .set_effect_posture(destinations.clone())
                    .unwrap()
            });
            gate.wait();
            let timer = worth_query_ops::OpsHome::new(&home)
                .set_schedule_posture(posture)
                .unwrap();
            let provider = edit.join().unwrap();
            assert!(timer.changed() && provider.changed());
            assert_ne!(timer.lsn(), provider.lsn());
        });
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .schedule_posture()
                .unwrap(),
            posture
        );
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .effect_posture()
                .unwrap(),
            destinations
        );
    }
    disk.crash();
    drop(home);
    let home = open();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .schedule_posture()
            .unwrap(),
        Running
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .effect_posture()
            .unwrap(),
        EffectPosture::Scoped([16].into())
    );
}
