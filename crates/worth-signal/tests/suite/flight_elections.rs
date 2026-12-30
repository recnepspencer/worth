//! A flight under `Once` has one leader and ends when it lands or is gone.
//! A wait that could never end is refused before it begins, through the
//! workers a waiter handed its work to as well.
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{mpsc, Mutex};
use std::thread;
use std::time::Duration;

use worth_signal::{Error, Joined, Landing, OnceFlightTable, OnceFlightTicket};

type Table = OnceFlightTable<&'static str, u64, u32>;

fn lead(table: &mut Table, key: &'static str, waiter: u32) -> OnceFlightTicket<&'static str> {
    let Ok(Joined::Lead(ticket)) = table.join(&key, waiter) else {
        panic!("{waiter} leads {key}")
    };
    ticket
}

fn wait(table: &mut Table, key: &'static str, waiter: u32) -> Landing<u64> {
    let Ok(Joined::Wait(landing)) = table.join(&key, waiter) else {
        panic!("{waiter} waits for {key}")
    };
    landing
}

// These callers stay until the leader ends the flight and its wait edges.
fn outcome(landing: Landing<u64>) -> Option<u64> {
    landing
        .wait_cancellable(&worth_exec::uncancellable_token(), || {})
        .unwrap()
}

fn refused(table: &mut Table, key: &'static str, waiter: u32) -> bool {
    matches!(table.join(&key, waiter), Err(Error::WaitCycle))
}

#[test]
fn one_caller_leads_and_every_waiter_receives_its_outcome() {
    let mut table = Table::new();
    let ticket = lead(&mut table, "a", 0);
    let landings: Vec<_> = (1..16).map(|id| wait(&mut table, "a", id)).collect();
    table.land(ticket, Some(7));
    assert!(landings.into_iter().all(|l| outcome(l) == Some(7)));
    // Nothing is held past the landing.
    let again = lead(&mut table, "a", 1);
    table.land(again, None);
}

#[test]
fn a_landing_with_no_outcome_lets_one_waiter_lead_and_the_rest_wait_for_it() {
    let mut table = Table::new();
    let ticket = lead(&mut table, "a", 0);
    let (first, second) = (wait(&mut table, "a", 1), wait(&mut table, "a", 2));
    table.land(ticket, None);
    assert_eq!((outcome(first), outcome(second)), (None, None));
    let retry = lead(&mut table, "a", 1);
    let second = wait(&mut table, "a", 2);
    table.land(retry, Some(3));
    assert_eq!(outcome(second), Some(3));
}

#[test]
fn a_leader_that_unwinds_wakes_its_waiters_and_one_of_them_leads() {
    let table = Mutex::new(Table::new());
    let (tx, rx) = mpsc::channel();
    thread::scope(|s| {
        let unwound = catch_unwind(AssertUnwindSafe(|| {
            let _ticket = lead(&mut table.lock().unwrap(), "a", 0);
            let landing = wait(&mut table.lock().unwrap(), "a", 1);
            s.spawn(|| tx.send(outcome(landing)).unwrap());
            panic!("the leader is gone");
        }));
        assert!(unwound.is_err());
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), None);
    });
    let mut table = table.into_inner().unwrap();
    // The dead leader waits for nothing, and nothing waits for it.
    let other = lead(&mut table, "b", 1);
    let retry = lead(&mut table, "a", 2);
    let landing = wait(&mut table, "a", 1);
    table.land(retry, Some(9));
    assert_eq!(outcome(landing), Some(9));
    table.land(other, None);
}

#[test]
fn a_ticket_ends_only_the_flight_it_leads() {
    let (mut table, mut other) = (Table::new(), Table::new());
    let ticket = lead(&mut table, "a", 0);
    let foreign = lead(&mut other, "a", 1);
    let landing = wait(&mut table, "a", 2);
    table.land(foreign, Some(1));
    let late = wait(&mut table, "a", 3);
    table.land(ticket, Some(2));
    assert_eq!((outcome(landing), outcome(late)), (Some(2), Some(2)));
}

#[test]
fn a_wait_that_closes_a_cycle_is_refused_and_leaves_the_others_waiting() {
    let mut table = Table::new();
    let (a, b, c) = (
        lead(&mut table, "a", 0),
        lead(&mut table, "b", 1),
        lead(&mut table, "c", 2),
    );
    assert!(refused(&mut table, "a", 0), "its own flight");
    let first = wait(&mut table, "b", 0);
    let second = wait(&mut table, "c", 1);
    assert!(refused(&mut table, "a", 2), "through two other leaders");
    // The refused caller waits for nothing: another may wait for it.
    let bystander = wait(&mut table, "c", 3);
    table.land(c, Some(3));
    assert_eq!((outcome(second), outcome(bystander)), (Some(3), Some(3)));
    table.land(b, Some(2));
    assert_eq!(outcome(first), Some(2));
    table.land(a, Some(1));
}

#[test]
fn a_workers_wait_counts_as_a_wait_of_every_parent_above_it() {
    let mut table = Table::new();
    let (parent, holder) = (lead(&mut table, "parent", 0), lead(&mut table, "held", 9));
    let outer = table.fork(0);
    table.enter(1, outer);
    let inner = table.fork(1);
    table.enter(2, inner);
    assert!(refused(&mut table, "parent", 2), "its own ancestor");
    let landing = wait(&mut table, "held", 2);
    assert!(refused(&mut table, "parent", 9), "the parent waits for 9");
    table.land(holder, Some(1));
    assert_eq!(outcome(landing), Some(1));
    table.leave(2);
    table.leave(1);
    // Off the parent's work, the thread is one more waiter.
    let landing = wait(&mut table, "parent", 2);
    table.land(parent, Some(4));
    assert_eq!(outcome(landing), Some(4));
}

#[test]
fn a_worker_may_wait_for_what_its_parent_began_after_handing_out_the_work() {
    let mut table = Table::new();
    let lineage = table.fork(0);
    // The parent works on one demand itself, a sibling of the worker's.
    table.enter(0, lineage);
    table.enter(1, lineage);
    let sibling = lead(&mut table, "sibling", 0);
    let landing = wait(&mut table, "sibling", 1);
    table.land(sibling, Some(5));
    assert_eq!(outcome(landing), Some(5));
}

#[test]
fn the_host_reading_trace_replays_on_the_election_table() {
    let mut table = Table::new();
    let trace = include_str!("../../../../proofs/quint/host/readings.itf.json");
    let mut steps = trace.lines().filter_map(|line| {
        let (_, tail) = line.split_once("\"op\": \"")?;
        let (op, tail) = tail.split_once("\", \"value\": ")?;
        Some((op, tail.split_once(',')?.0.parse::<usize>().unwrap()))
    });
    let first = lead(&mut table, "produce", 1);
    let other = lead(&mut table, "other", 2);
    let waiting = wait(&mut table, "produce", 2);
    assert_eq!(steps.next(), Some(("wait", 2)));
    assert_eq!(
        steps.next(),
        Some(("refuse", usize::from(refused(&mut table, "other", 1))))
    );
    table.land(first, None);
    assert_eq!(
        steps.next(),
        Some(("unwind", usize::from(outcome(waiting).is_some())))
    );
    table.land(other, None);
    let slots = ["save-a", "save-b"].map(|key| lead(&mut table, key, 1));
    assert_eq!(steps.next(), Some(("batch", slots.len())));
    for slot in slots {
        table.land(slot, Some(1));
    }
    assert_eq!(steps.collect::<Vec<_>>(), [("drop", 0), ("full", 2)]);
}

#[test]
fn cancellation_removes_only_the_abandoned_wait_even_after_re_election() {
    let mut table = Table::new();
    let a = lead(&mut table, "a", 1);
    let b = lead(&mut table, "b", 2);
    let old = wait(&mut table, "a", 2);
    assert!(refused(&mut table, "b", 1));
    let source = worth_exec::CancellationSource::new();
    source.cancel();
    let result = old.wait_cancellable(&source.token(), || table.unwait(&"a", 2, &old));
    assert_eq!(result, Err(worth_exec::Error::Cancelled));
    let reverse = wait(&mut table, "b", 1);
    table.unwait(&"b", 1, &reverse);
    table.land(a, Some(1));
    let next = lead(&mut table, "a", 1);
    let current = wait(&mut table, "a", 2);
    table.unwait(&"a", 2, &old);
    table.unwait(&"a", 3, &current);
    assert!(refused(&mut table, "b", 1));
    table.land(next, Some(2));
    assert_eq!(outcome(current), Some(2));
    table.land(b, None);
}
