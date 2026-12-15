//! A flight table coalesces fetches per key: one caller leads, the rest
//! wait or are served what is held, a stale value serves while it is
//! refreshed, and a cooldown bounds forced refetches.
use std::num::NonZeroU32;

use worth_signal::{
    Backoff, FlightLook, FlightPolicy, FlightTable, FlightTicket, RetryLimit, RetryPolicy, Tick,
    TickSpan,
};

type Table = FlightTable<&'static str, &'static str>;

fn span(ticks: u64) -> TickSpan {
    TickSpan::new(ticks).unwrap()
}

fn table() -> Table {
    FlightTable::new(FlightPolicy {
        retry: RetryPolicy {
            limit: RetryLimit::Attempts(NonZeroU32::new(2).unwrap()),
            backoff: Backoff::Fixed(span(5)),
        },
        max_age: span(50),
        stale: span(50),
        cooldown: span(20),
    })
}

fn look(table: &mut Table, at: u64, wants: &'static str) -> FlightLook<&'static str, &'static str> {
    table
        .look(&"issuer", Tick::new(at), &|v| v.contains(wants))
        .unwrap()
}

fn lead(look: FlightLook<&'static str, &'static str>) -> FlightTicket<&'static str> {
    let FlightLook::Lead(ticket) = look else {
        panic!("expected to lead")
    };
    ticket
}

fn ready(look: FlightLook<&'static str, &'static str>) -> &'static str {
    let FlightLook::Ready(value) = look else {
        panic!("expected a value")
    };
    value
}

#[test]
fn one_caller_leads_and_the_rest_wait_for_its_landing() {
    let mut table = table();
    let ticket = lead(look(&mut table, 0, ""));
    assert!(matches!(look(&mut table, 1, ""), FlightLook::Wait));
    assert!(matches!(look(&mut table, 2, "a"), FlightLook::Wait));
    table.complete(ticket, Some("keys:a")).unwrap();
    assert_eq!(ready(look(&mut table, 3, "a")), "keys:a");
    assert_eq!(ready(look(&mut table, 4, "")), "keys:a", "no second fetch");
}

#[test]
fn an_aged_value_serves_stale_while_one_refresh_runs() {
    let mut table = table();
    let first = lead(look(&mut table, 0, ""));
    table.complete(first, Some("keys:old")).unwrap();
    assert_eq!(ready(look(&mut table, 49, "")), "keys:old");
    let refresh = lead(look(&mut table, 50, ""));
    assert_eq!(
        ready(look(&mut table, 51, "")),
        "keys:old",
        "the stale value still serves"
    );
    table.complete(refresh, Some("keys:new")).unwrap();
    assert_eq!(ready(look(&mut table, 52, "")), "keys:new");
}

#[test]
fn an_unsatisfying_value_refetches_only_after_the_cooldown() {
    let mut table = table();
    let first = lead(look(&mut table, 0, ""));
    table.complete(first, Some("keys:a")).unwrap();
    assert!(matches!(look(&mut table, 5, "b"), FlightLook::Unsatisfied));
    assert!(matches!(look(&mut table, 19, "b"), FlightLook::Unsatisfied));
    let forced = lead(look(&mut table, 20, "b"));
    assert!(matches!(look(&mut table, 21, "b"), FlightLook::Wait));
    table.complete(forced, Some("keys:a,b")).unwrap();
    assert_eq!(ready(look(&mut table, 22, "b")), "keys:a,b");
    assert!(
        matches!(look(&mut table, 23, "c"), FlightLook::Unsatisfied),
        "cooled again"
    );
}

#[test]
fn a_failed_fetch_retries_after_backoff_then_cools_down() {
    let mut table = table();
    let first = lead(look(&mut table, 0, ""));
    table.complete(first, None).unwrap();
    assert!(
        matches!(look(&mut table, 1, ""), FlightLook::Unavailable),
        "backing off"
    );
    let retry = lead(look(&mut table, 5, ""));
    table.complete(retry, None).unwrap();
    assert!(
        matches!(look(&mut table, 6, ""), FlightLook::Unavailable),
        "attempts spent"
    );
    assert!(matches!(look(&mut table, 24, ""), FlightLook::Unavailable));
    let again = lead(look(&mut table, 25, ""));
    table.complete(again, Some("keys:a")).unwrap();
    assert_eq!(ready(look(&mut table, 26, "")), "keys:a");
}

#[test]
fn keys_fly_independently() {
    let mut table = table();
    let one = lead(table.look(&"one", Tick::new(0), &|_| true).unwrap());
    let two = table.look(&"two", Tick::new(0), &|_| true).unwrap();
    assert!(
        matches!(two, FlightLook::Lead(_)),
        "another key is not waiting on the first"
    );
    table.complete(one, Some("one")).unwrap();
    assert_eq!(
        ready(table.look(&"one", Tick::new(1), &|_| true).unwrap()),
        "one"
    );
}
