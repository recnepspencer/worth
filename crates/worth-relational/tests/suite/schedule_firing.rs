//! Schedules fire each occurrence exactly once: in one commit with the
//! action's writes and the durable frontier, never again after a reopen,
//! and catching up missed periods when asked to.

use std::time::Duration;

use worth_id::{EntityId, TableId};
use worth_relational::{ScheduleSpec, MAIN};
use worth_signal::{MissedTicks, Temporal, Tick, TickSpan};
use worth_store::RamDisk;

use super::fixture::{clock, label, open, schema};

const SECOND: u64 = 1_000_000;
const TICKER: u64 = 7;

fn spec() -> ScheduleSpec {
    let period = TickSpan::new(SECOND).unwrap();
    ScheduleSpec::new(
        EntityId::new(TableId::new(60), 1, 0),
        Temporal::Interval {
            period,
            missed: MissedTicks::CatchUpAll,
        },
        TICKER,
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
