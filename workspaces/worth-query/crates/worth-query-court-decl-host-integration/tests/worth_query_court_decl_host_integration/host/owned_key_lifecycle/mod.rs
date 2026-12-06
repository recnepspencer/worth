//! Owner-scoped lookup across the first and last owning edge.
mod action;
mod program;
mod schema;

use std::path::Path;

use self::action::{Access, Operation};
use self::program::Program;
use worth_query_host::{
    facade::{
        admission::authenticated_principal::WorthQueryAdmissionClock, WorthQueryHomeCloseOptions,
        DEFAULT_HOST_EXECUTION_POLICY,
    },
    Home,
};

const KEY: u64 = 7;
const SIBLING: u64 = 8;
const VALUE: u64 = 23;

#[test]
fn memory_home_seeks_the_key_before_first_insert_and_after_last_retirement() {
    let clock = WorthQueryAdmissionClock::system();
    let home = program::open(None, &clock);
    assert_eq!(run(&home, &clock, KEY, Operation::Read), None);
    insert_and_retire(&home, &clock);
    assert_eq!(run(&home, &clock, KEY, Operation::Read), None);
}

#[test]
fn live_directory_home_seeks_the_key_before_first_insert_and_after_last_retirement() {
    let directory = worth_harness::tooling::fixture_path::unique_path("owned-key-live");
    let clock = WorthQueryAdmissionClock::system();
    let home = program::open(Some(&directory), &clock);
    assert_eq!(run(&home, &clock, KEY, Operation::Read), None);
    insert_and_retire(&home, &clock);
    assert_eq!(run(&home, &clock, KEY, Operation::Read), None);
}

#[test]
fn directory_checkpoints_preserve_owned_key_absence_before_first_insert_and_after_last_retirement()
{
    let directory = worth_harness::tooling::fixture_path::unique_path("owned-key-lifecycle");
    let clock = WorthQueryAdmissionClock::system();
    let home = program::open(Some(&directory), &clock);
    assert_eq!(run(&home, &clock, KEY, Operation::Read), None);
    let home = checkpoint_and_reopen(home, &directory, &clock);
    assert_eq!(run(&home, &clock, KEY, Operation::Read), None);
    insert_and_retire(&home, &clock);
    let home = checkpoint_and_reopen(home, &directory, &clock);
    assert_eq!(run(&home, &clock, KEY, Operation::Read), None);
}

fn insert_and_retire(home: &Home<Program>, clock: &WorthQueryAdmissionClock) {
    assert_eq!(run(home, clock, KEY, Operation::Insert(VALUE)), None);
    assert_eq!(run(home, clock, KEY, Operation::Read), Some(VALUE));
    assert_eq!(run(home, clock, SIBLING, Operation::Read), None);
    run(home, clock, KEY, Operation::Retire);
}

fn run(
    home: &Home<Program>,
    clock: &WorthQueryAdmissionClock,
    key: u64,
    operation: Operation,
) -> Option<u64> {
    home.local_session(program::local_principal(), clock)
        .expect("the principal opens a session")
        .run(Access {
            parent: 1,
            key,
            operation,
        })
        .unwrap_or_else(|denial| panic!("{operation:?} for key {key} succeeds: {denial:?}"))
        .into_result()
}

fn checkpoint_and_reopen(
    home: Home<Program>,
    directory: &Path,
    clock: &WorthQueryAdmissionClock,
) -> Home<Program> {
    home.checkpoint(DEFAULT_HOST_EXECUTION_POLICY)
        .expect("Directory checkpoint");
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap_or_else(|denial| panic!("Home closes: {denial:?}"))
        .reclaim();
    program::open(Some(directory), clock)
}
