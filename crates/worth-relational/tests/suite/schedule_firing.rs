//! Schedules fire each occurrence exactly once: in one commit with the
//! action's writes and the durable frontier, never again after a reopen,
//! and catching up missed periods when asked to.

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

fn ready(home: &worth_relational::Home) {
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
