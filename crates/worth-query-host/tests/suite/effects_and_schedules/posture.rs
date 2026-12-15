use super::{
    clock, enroll, ticket, Acted, File, Home, HomeConfig, MissedTicks, Ops, RamDisk, RamMedia, Run,
    Temporal, TickSpan, MAIN,
};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Barrier,
};
use std::time::Duration;
use worth_query_host::{
    BranchId, CursorKey, EffectPosture, HomeId,
    SchedulePosture::{Paused, Running},
};

#[test]
fn compile_fences_keep_schedule_posture_operator_only() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/suite/ui/session_schedule_posture.rs");
    cases.pass("tests/suite/ui/home_schedule_posture.rs");
}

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
        let calls = calls.clone();
        Home::<Ops>::builder(RamMedia::new(disk), config(n))
            .on_schedule::<File>(move |_, _| {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(())
            })
            .open()
            .unwrap()
            .0
    };
    let parent = open(&RamDisk::new(), 1);
    assert_eq!(parent.schedule_posture().unwrap(), Running);
    let session = parent.session(enroll(&parent, "scheduler")).unwrap();
    let subject = ticket(&session);
    let every = Temporal::Interval {
        period: TickSpan::new(1_000_000).unwrap(),
        missed: MissedTicks::CatchUpAll,
    };
    session
        .act::<File, _>(Run::Fresh, subject.id(), None, |w| {
            w.schedule::<File>(b"daily", every)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(parent.tick_schedules(MAIN).unwrap().is_empty());
    clock.advance(Duration::from_secs(1)).unwrap();
    assert_eq!(
        parent.tick_schedules(MAIN).unwrap()[0].occurrence.ordinal(),
        1
    );
    clock.advance(Duration::from_secs(1)).unwrap();
    let branch = parent.fork_environment(&session, "preview").unwrap();
    assert_eq!(parent.schedule_posture().unwrap(), Running);
    assert_eq!(parent.next_wake(branch).unwrap(), None);
    assert!(parent.tick_schedules(branch).unwrap().is_empty());

    let disk = RamDisk::new();
    let (child, _) = parent
        .environment_fork(RamMedia::new(&disk), config(2))
        .unwrap();
    let quiet = |h: &Home<Ops>| {
        assert_eq!(h.schedule_posture().unwrap(), Paused);
        let before = h.media_counters();
        assert_eq!(h.next_wake(MAIN).unwrap(), None);
        assert!(h.tick_schedules(MAIN).unwrap().is_empty());
        assert_eq!(h.media_counters().reads, before.reads);
        assert_eq!(h.media_counters().writes, before.writes);
    };
    quiet(&child);
    assert!(child.next_wake(BranchId::new(9999)).is_err());
    assert!(child.tick_schedules(BranchId::new(9999)).is_err());
    child
        .effects()
        .set_effect_posture(EffectPosture::Scoped([7].into()))
        .unwrap();
    child.checkpoint().unwrap();
    assert_eq!(child.home_id(), HomeId::from_bytes([2; 16]));
    assert_ne!(child.home_id(), parent.home_id());
    let before_crash = child.recovery_epoch();
    drop(child);
    disk.crash();
    let child = open(&disk, 2);
    assert!(
        child.recovery_epoch() > before_crash,
        "every reopen begins a later epoch"
    );
    quiet(&child);
    child.set_schedule_posture(Running).unwrap();
    let (nested, _) = child
        .environment_fork(RamMedia::new(&RamDisk::new()), config(3))
        .unwrap();
    assert_eq!(
        nested.effects().effect_posture().unwrap(),
        EffectPosture::Inert
    );
    quiet(&nested);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let second = parent.tick_schedules(MAIN).unwrap();
    assert_eq!(second[0].occurrence.ordinal(), 2);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        child.tick_schedules(MAIN).unwrap()[0].occurrence,
        second[0].occurrence
    );
    quiet(&nested);
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    nested.close().unwrap();
    assert!(nested.next_wake(MAIN).is_err());
    assert!(nested.tick_schedules(MAIN).is_err());
    assert!(nested.schedule_posture().is_err());
    assert!(nested.set_schedule_posture(Running).is_err());
}

#[test]
fn concurrent_destination_and_schedule_edits_both_survive_restart() {
    let disk = RamDisk::new();
    let config = HomeConfig::new(super::HOME, clock(), CursorKey::new([7; 32]));
    let open = || {
        Home::<Ops>::open(RamMedia::new(&disk), config.clone())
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
                home.effects()
                    .set_effect_posture(destinations.clone())
                    .unwrap()
            });
            gate.wait();
            let timer = home.set_schedule_posture(posture).unwrap();
            let provider = edit.join().unwrap();
            assert!(timer.changed() && provider.changed());
            assert_ne!(timer.lsn(), provider.lsn());
        });
        assert_eq!(home.schedule_posture().unwrap(), posture);
        assert_eq!(home.effects().effect_posture().unwrap(), destinations);
    }
    disk.crash();
    drop(home);
    let home = open();
    assert_eq!(home.schedule_posture().unwrap(), Running);
    assert_eq!(
        home.effects().effect_posture().unwrap(),
        EffectPosture::Scoped([16].into())
    );
}
