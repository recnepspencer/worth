//! A close discards each memory-only branch under that branch's own lane:
//! a fork appended but still waiting to be shown behind another branch's
//! held sync is listed only once readers see it, and a branch the close
//! must leave keeps its lane.

use std::sync::Arc;
use std::thread::yield_now;

use worth_authz::BranchProtection;
use worth_home::{ForkNote, Home};
use worth_relational::{DurabilityPolicy, Sharing, MAIN};
use worth_store::RamDisk;

use super::fixture::{clock, config, home, schema};
use super::gates::{spawn, Gate, Gated, GatedMedia};

#[test]
fn a_close_discards_a_memory_only_fork_still_shown_behind_another_branch_sync() {
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::WalSync, &gate);
    let home = Home::open_shared(media, schema(), config(&clock()))
        .unwrap()
        .0;
    let source = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    gate.arm();
    let durable = {
        let home = home.clone();
        spawn(move || home.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None))
    };
    // The durable fork parks in its fsync, unshown, holding main's lane;
    // a memory-only fork of another source changes the branch set too, so
    // readers see it only after.
    gate.await_parked();
    let speculative = {
        let home = home.clone();
        spawn(move || home.fork(source, DurabilityPolicy::MemoryOnly, ForkNote::None))
    };
    while home.unshown_deltas().unwrap() < 2 {
        yield_now();
    }
    let mut closing = {
        let home = home.clone();
        spawn(move || home.close())
    };
    while !home.is_closing() {
        yield_now();
    }
    // Room for a close that lists branches readers cannot see yet to
    // refuse; one that waits for them cannot finish while the sync parks.
    for _ in 0..1_000 {
        if closing.finished() {
            break;
        }
        yield_now();
    }
    assert!(!closing.finished(), "the close waits for the held sync");
    gate.release();
    let durable = durable.finish("the durable fork").unwrap();
    let speculative = speculative.finish("the memory-only fork").unwrap();
    closing.finish("the close").unwrap();
    assert!(home.branch(durable).is_ok(), "a durable fork outlives it");
    assert!(
        home.branch(speculative).is_err(),
        "the memory-only fork is discarded"
    );
    assert_eq!(home.unshown_deltas().unwrap(), 0);
}

#[test]
fn a_memory_only_fork_the_close_must_not_delete_keeps_its_lane() {
    let home = home();
    let kept = home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
        .unwrap();
    let protection = BranchProtection::open().forbid_delete();
    home.set_sharing(kept, Sharing::Shared(protection), None)
        .unwrap();
    let lanes = home.branch_lanes();
    home.close().unwrap();
    assert!(home.branch(kept).is_ok(), "a protected fork outlives it");
    assert_eq!(home.branch_lanes(), lanes, "its lane stays registered");
}
