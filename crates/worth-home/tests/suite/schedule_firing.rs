//! Schedules fire each occurrence exactly once: in one commit with the
//! action's writes and the durable frontier, never again after a reopen,
//! and catching up missed periods when asked to.

mod checkpoint_posture;
mod epoch_ticks;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::thread;
use std::time::Duration;

use worth_id::{EntityId, TableId};
use worth_relational::{Error, ScheduleSpec, MAIN};
use worth_signal::{MissedTicks, Temporal, Tick, TickSpan};
use worth_store::RamDisk;

use super::fixture::{clock, label, open, schema};

const SECOND: u64 = 1_000_000;
const TICKER: u64 = 7;

pub(super) fn spec() -> ScheduleSpec {
    every_second(1, TICKER)
}

fn every_second(slot: u64, action: u64) -> ScheduleSpec {
    let period = TickSpan::new(SECOND).unwrap();
    ScheduleSpec::new(
        EntityId::new(TableId::new(60), slot, 0),
        Temporal::Interval {
            period,
            missed: MissedTicks::CatchUpAll,
        },
        action,
    )
}

fn ready(home: &worth_home::Home) {
    home.register_action(TICKER, |tx, occurrence| {
        label(tx, &format!("tick {}", occurrence.ordinal()), 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn an_interval_fires_once_per_elapsed_period() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    ready(&home);
    home.act(MAIN, |tx| tx.define_schedule(spec())).unwrap();
    let activated = home.fire_due(MAIN).unwrap().len();
    clock.advance(Duration::from_secs(1)).unwrap();
    assert_eq!(home.fire_due(MAIN).unwrap().len(), 1);
    assert!(home.fire_due(MAIN).unwrap().is_empty());
    assert_eq!(activated, 0);
}

#[test]
fn a_firing_commits_its_writes_with_its_frontier_and_is_not_repeated_after_reopen() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    ready(&home);
    home.act(MAIN, |tx| tx.define_schedule(spec())).unwrap();
    home.fire_due(MAIN).unwrap();
    clock.advance(Duration::from_secs(1)).unwrap();
    let fired = home.fire_due(MAIN).unwrap();
    assert_eq!(fired[0].occurrence.ordinal(), 1);
    assert!(fired[0].receipt.commit().is_some());
    disk.crash();
    drop(home);
    let reopened = open(&disk, schema(), &clock);
    ready(&reopened);
    assert!(reopened.fire_due(MAIN).unwrap().is_empty());
    clock.advance(Duration::from_secs(1)).unwrap();
    assert_eq!(reopened.fire_due(MAIN).unwrap()[0].occurrence.ordinal(), 2);
}

#[test]
fn missed_periods_are_caught_up_one_firing_each() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    ready(&home);
    home.act(MAIN, |tx| tx.define_schedule(spec())).unwrap();
    home.fire_due(MAIN).unwrap();
    clock.advance(Duration::from_secs(3)).unwrap();
    let ordinals: Vec<u64> = home
        .fire_due(MAIN)
        .unwrap()
        .iter()
        .map(|fired| fired.occurrence.ordinal())
        .collect();
    assert_eq!(ordinals, vec![1, 2, 3]);
}

#[test]
fn the_next_wake_is_the_next_period_boundary() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    ready(&home);
    home.act(MAIN, |tx| tx.define_schedule(spec())).unwrap();
    home.fire_due(MAIN).unwrap();
    assert_eq!(
        home.next_wake(MAIN).unwrap(),
        Some(Tick::new(1_000_000 + SECOND))
    );
}

#[test]
fn concurrent_firers_fire_each_occurrence_exactly_once() {
    const FIRERS: usize = 8;
    const PERIODS: u64 = 40;
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    // Each attempt labels a fresh name, so a repeated occurrence would
    // commit rather than trip the unique law.
    let attempts = Arc::new(AtomicU64::new(0));
    let attempt = attempts.clone();
    home.register_action(TICKER, move |tx, _| {
        label(
            tx,
            &format!("attempt {}", attempt.fetch_add(1, Ordering::SeqCst)),
            1,
        );
        Ok(())
    })
    .unwrap();
    home.act(MAIN, |tx| tx.define_schedule(spec())).unwrap();
    home.fire_due(MAIN).unwrap();
    let fired = Mutex::new(Vec::new());
    for _ in 0..PERIODS {
        clock.advance(Duration::from_secs(1)).unwrap();
        let start = Barrier::new(FIRERS);
        thread::scope(|scope| {
            for _ in 0..FIRERS {
                scope.spawn(|| {
                    start.wait();
                    loop {
                        match home.fire_due(MAIN) {
                            Ok(firings) => {
                                fired
                                    .lock()
                                    .unwrap()
                                    .extend(firings.iter().map(|fired| fired.occurrence.ordinal()));
                                return;
                            }
                            Err(Error::Conflict(_)) => continue,
                            Err(refused) => panic!("a firing refused: {refused}"),
                        }
                    }
                });
            }
        });
    }
    let mut fired = fired.into_inner().unwrap();
    fired.sort_unstable();
    assert_eq!(fired, (1..=PERIODS).collect::<Vec<_>>());
}

#[test]
fn a_schedule_removed_by_an_earlier_firing_of_the_same_pass_does_not_fire() {
    const REMOVER: u64 = 8;
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    ready(&home);
    let (first, second) = (every_second(1, REMOVER), every_second(2, TICKER));
    home.register_action(REMOVER, move |tx, _| tx.remove_schedule(second.id()))
        .unwrap();
    home.act(MAIN, |tx| {
        tx.define_schedule(first)?;
        tx.define_schedule(second)
    })
    .unwrap();
    home.fire_due(MAIN).unwrap();
    clock.advance(Duration::from_secs(1)).unwrap();
    let fired = home.fire_due(MAIN).unwrap();
    let schedules: Vec<EntityId> = fired
        .iter()
        .map(|fired| fired.occurrence.schedule())
        .collect();
    assert_eq!(
        schedules,
        vec![first.id()],
        "the removed schedule never fires"
    );
    assert!(home.fire_due(MAIN).unwrap().is_empty());
}

#[test]
fn catch_up_stops_at_the_budget_and_restarts_exactly_after_the_last_receipt() {
    use worth_relational::SchedulePosture::{Paused, Running};
    let (disk, clock) = (RamDisk::new(), clock());
    let reopen = || {
        let home = open(&disk, schema(), &clock);
        home.register_action(TICKER, |_, _| Ok(())).unwrap();
        home
    };
    let home = reopen();
    home.act(MAIN, |tx| tx.define_schedule(spec())).unwrap();
    assert!(home.fire_due(MAIN).unwrap().is_empty());
    home.set_schedule_posture(Paused).unwrap();
    clock.advance(Duration::from_secs(1027)).unwrap();
    assert_eq!(home.next_wake(MAIN).unwrap(), None);
    assert!(home.fire_due(MAIN).unwrap().is_empty());
    home.set_schedule_posture(Running).unwrap();
    let first = home.fire_due(MAIN).unwrap();
    assert!(first.iter().map(|f| f.occurrence.ordinal()).eq(1..=1024));
    let stop = home.set_schedule_posture(Paused).unwrap();
    assert!(first.last().unwrap().receipt.lsn() < stop.lsn());
    disk.crash();
    drop(home);
    let home = reopen();
    assert_eq!(home.schedule_posture().unwrap(), Paused);
    assert!(home.fire_due(MAIN).unwrap().is_empty());
    home.set_schedule_posture(Running).unwrap();
    let rest = home.fire_due(MAIN).unwrap();
    assert!(rest.iter().map(|f| f.occurrence.ordinal()).eq(1025..=1027));
    assert_eq!(
        home.next_wake(MAIN).unwrap(),
        Some(Tick::new(1029 * SECOND))
    );
}

#[test]
fn even_a_refused_handler_cannot_spend_an_occurrence_across_pause_and_resume() {
    use worth_relational::SchedulePosture::{Paused, Running};
    let clock = clock();
    let home = open(&RamDisk::new(), schema(), &clock);
    let gate = Arc::new(Barrier::new(2));
    let worker = gate.clone();
    let calls = AtomicU64::new(0);
    home.register_action(TICKER, move |_, _| {
        if calls.fetch_add(1, Ordering::SeqCst) == 0 {
            worker.wait();
            worker.wait();
        }
        Err(Error::UnknownEntity(spec().id()))
    })
    .unwrap();
    home.act(MAIN, |tx| tx.define_schedule(spec())).unwrap();
    home.fire_due(MAIN).unwrap();
    clock.advance(Duration::from_secs(1)).unwrap();
    thread::scope(|scope| {
        let attempt = scope.spawn(|| home.fire_due(MAIN));
        gate.wait();
        home.set_schedule_posture(Paused).unwrap();
        home.set_schedule_posture(Running).unwrap();
        gate.wait();
        assert!(matches!(attempt.join().unwrap(), Err(Error::Conflict(_))));
    });
    let retry = home.fire_due(MAIN).unwrap();
    assert_eq!(retry[0].occurrence.ordinal(), 1);
    assert_eq!(retry[0].refused, Some(Error::UnknownEntity(spec().id())));
    assert!(home.fire_due(MAIN).unwrap().is_empty());
}

#[test]
fn posture_recovery_refuses_either_malformed_tag_even_before_a_valid_replacement() {
    use super::fixture::config;
    use worth_home::Home;
    use worth_relational::{EffectPosture, SchedulePosture};
    use worth_store::{Durability, RamMedia, Store, StoreConfig};
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    let id = home.home_id();
    home.set_schedule_posture(SchedulePosture::Paused).unwrap();
    home.set_schedule_posture(SchedulePosture::Running).unwrap();
    home.set_effect_posture(EffectPosture::Inert).unwrap();
    drop(home);
    let (_, log) = Store::open(RamMedia::new(&disk), StoreConfig::new(id)).unwrap();
    let [start, paused, running, inert] = log.records() else {
        panic!("expected three posture writes")
    };
    // Identify each tag by changing just that control on a fixed clock.
    for (old, new) in [(paused, running), (running, inert)] {
        let mut bytes = old.payload().to_vec();
        let mut changes = bytes
            .iter_mut()
            .zip(new.payload())
            .filter(|(a, b)| **a != **b);
        *changes.next().unwrap().0 = 99;
        assert!(changes.next().is_none());
        let bad = RamDisk::new();
        let (store, _) = Store::open(RamMedia::new(&bad), StoreConfig::new(id)).unwrap();
        for payload in [start.payload(), &bytes, new.payload()] {
            assert!(matches!(
                store
                    .commit(payload, Durability::StrictFullSync, ())
                    .unwrap(),
                worth_store::Commit::Durable(_)
            ));
        }
        drop(store);
        assert_eq!(
            Home::open(RamMedia::new(&bad), schema(), config(&clock)).err(),
            Some(Error::Corrupt("home posture row"))
        );
    }
}

#[test]
fn first_activation_after_a_pause_keeps_an_already_due_absolute_reminder() {
    use worth_relational::SchedulePosture::{Paused, Running};
    let clock = clock();
    let home = open(&RamDisk::new(), schema(), &clock);
    ready(&home);
    let at = Tick::new(2 * SECOND);
    let reminder = ScheduleSpec::new(spec().id(), Temporal::AtOrAfter(at), TICKER);
    home.set_schedule_posture(Paused).unwrap();
    home.act(MAIN, |tx| tx.define_schedule(reminder)).unwrap();
    assert!(home.fire_due(MAIN).unwrap().is_empty());
    clock.advance(Duration::from_secs(1)).unwrap();
    home.set_schedule_posture(Running).unwrap();
    assert_eq!(home.next_wake(MAIN).unwrap(), Some(at));
    assert_eq!(home.fire_due(MAIN).unwrap().len(), 1);
    assert_eq!(home.next_wake(MAIN).unwrap(), None);
    assert!(home.fire_due(MAIN).unwrap().is_empty());
}

#[test]
fn seeded_posture_changes_preserve_due_work_across_rewinds_and_crashes() {
    use worth_relational::{
        EffectPosture,
        SchedulePosture::{Paused, Running},
    };
    // Every three-turn combination of timer admission and crash placement.
    for seed in 0_u64..64 {
        let (disk, clock) = (RamDisk::new(), clock());
        let reopen = || {
            let home = open(&disk, schema(), &clock);
            home.register_action(TICKER, |_, _| Ok(())).unwrap();
            home
        };
        let mut home = reopen();
        home.act(MAIN, |tx| tx.define_schedule(spec())).unwrap();
        home.fire_due(MAIN).unwrap();
        let mut through = 0;
        for turn in 1..=3 {
            clock.advance(Duration::from_secs(1)).unwrap();
            let bits = seed >> (2 * (turn - 1));
            let timer = if bits & 1 == 0 { Paused } else { Running };
            home.set_schedule_posture(timer).unwrap();
            let outbound = EffectPosture::Scoped([turn].into());
            home.set_effect_posture(outbound.clone()).unwrap();
            home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
            assert_eq!(home.schedule_posture().unwrap(), timer, "seed {seed}");
            home.expected_head(MAIN)
                .and_then(|head| home.redo(&head, &head, None))
                .unwrap();
            if bits & 2 != 0 {
                disk.crash();
                drop(home);
                home = reopen();
            }
            assert_eq!(home.effect_posture().unwrap(), outbound, "seed {seed}");
            let fired = home.fire_due(MAIN).unwrap();
            let end = if timer == Running { turn } else { through };
            assert!(
                fired
                    .iter()
                    .map(|f| f.occurrence.ordinal())
                    .eq(through + 1..=end),
                "seed {seed}, turn {turn}"
            );
            through = end;
        }
    }
}

#[test]
fn a_missing_handler_preserves_receipts_on_both_sides_of_the_failure() {
    let time = clock();
    let home = open(&RamDisk::new(), schema(), &time);
    home.register_action(TICKER, |tx, occurrence| {
        label(tx, &format!("timer {}", occurrence.schedule().slot()), 1);
        Ok(())
    })
    .unwrap();
    home.act(MAIN, |tx| {
        tx.define_schedule(every_second(1, TICKER))?;
        tx.define_schedule(every_second(2, 99))?;
        tx.define_schedule(every_second(3, TICKER))
    })
    .unwrap();
    home.fire_due(MAIN).unwrap();
    time.advance(Duration::from_secs(1)).unwrap();
    let fired = home.fire_due(MAIN).unwrap();
    assert_eq!(
        fired
            .iter()
            .map(|f| f.occurrence.schedule().slot())
            .collect::<Vec<_>>(),
        [1, 3]
    );
    assert!(fired.iter().all(|f| f.receipt.commit().is_some()));
    assert_eq!(home.fire_due(MAIN), Err(Error::UnknownAction(99)));
}

#[test]
fn configured_catch_up_resumes_after_each_bounded_turn() {
    let clock = clock();
    let config = super::fixture::config(&clock).schedule(worth_home::SchedulePolicy {
        catch_up: 2.try_into().unwrap(),
        ..Default::default()
    });
    let (home, _) = worth_home::Home::open(
        worth_store::RamMedia::new(&RamDisk::new()),
        schema(),
        config,
    )
    .unwrap();
    ready(&home);
    home.act(MAIN, |tx| tx.define_schedule(spec())).unwrap();
    assert!(home.fire_due(MAIN).unwrap().is_empty());
    clock.advance(Duration::from_secs(5)).unwrap();
    for expected in [vec![1, 2], vec![3, 4], vec![5]] {
        let fired = home.fire_due(MAIN).unwrap();
        assert!(fired.iter().map(|f| f.occurrence.ordinal()).eq(expected));
    }
}
