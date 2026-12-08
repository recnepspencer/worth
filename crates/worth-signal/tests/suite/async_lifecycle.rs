//! Obligation records under the four policies: retry, timeout, supersede
//! and stale-while-revalidate, as pure transitions over explicit ticks.

use std::num::NonZeroU32;

use worth_signal::{
    AsyncPolicy, AttemptId, Backoff, Command, Error, Event, ObligationId, ObligationTable, Outcome,
    Phase, RetryPolicy, Serving, Supersede, Tick, TickSpan, WaiterId,
};

const FETCH: ObligationId = ObligationId::new(7);

fn span(ticks: u64) -> TickSpan {
    TickSpan::new(ticks).expect("positive span")
}

fn table(policy: AsyncPolicy) -> ObligationTable {
    let mut table = ObligationTable::new();
    table.register(FETCH, policy).expect("register");
    table
}

fn at(table: &mut ObligationTable, now: u64, event: Event) -> Vec<Command> {
    table
        .apply(FETCH, event, Tick::new(now))
        .expect("transition")
}

fn waiter(raw: u64) -> Event {
    Event::Await {
        waiter: WaiterId::new(raw),
    }
}

fn settled(attempt: u64, outcome: Outcome) -> Event {
    Event::Settled {
        attempt: AttemptId::new(attempt),
        outcome,
    }
}

fn start(attempt: u64) -> Command {
    Command::Start {
        attempt: AttemptId::new(attempt),
    }
}

#[test]
fn failed_tries_back_off_exponentially_up_to_the_cap_then_fail() {
    let retry = RetryPolicy {
        max_attempts: NonZeroU32::new(4).expect("nonzero"),
        backoff: Backoff::Exponential {
            initial: span(2),
            cap: span(5),
        },
    };
    let mut table = table(AsyncPolicy {
        retry,
        ..AsyncPolicy::once()
    });
    assert_eq!(at(&mut table, 0, waiter(1)), [start(0)]);
    assert_eq!(
        at(&mut table, 1, settled(0, Outcome::Failed)),
        [Command::Wake { at: Tick::new(3) }]
    );
    assert_eq!(at(&mut table, 2, Event::Elapse), []);
    assert_eq!(at(&mut table, 3, Event::Elapse), [start(1)]);
    assert_eq!(
        at(&mut table, 3, settled(1, Outcome::Failed)),
        [Command::Wake { at: Tick::new(7) }]
    );
    assert_eq!(at(&mut table, 7, Event::Elapse), [start(2)]);
    assert_eq!(
        at(&mut table, 7, settled(2, Outcome::Failed)),
        [Command::Wake { at: Tick::new(12) }]
    );
    assert_eq!(at(&mut table, 12, Event::Elapse), [start(3)]);
    assert_eq!(
        at(&mut table, 12, settled(3, Outcome::Failed)),
        [Command::Fail { tries: 4 }]
    );
    assert_eq!(
        table.phase(FETCH).expect("phase"),
        Phase::Failed { tries: 4 }
    );
}

#[test]
fn timed_out_attempt_is_aborted_and_its_late_result_refused() {
    let retry = RetryPolicy {
        max_attempts: NonZeroU32::new(2).expect("nonzero"),
        backoff: Backoff::Fixed(span(1)),
    };
    let mut table = table(AsyncPolicy {
        retry,
        timeout: Some(span(10)),
        ..AsyncPolicy::once()
    });
    assert_eq!(
        at(&mut table, 0, waiter(1)),
        [start(0), Command::Wake { at: Tick::new(10) }]
    );
    assert_eq!(table.next_wake(), Some((Tick::new(10), FETCH)));
    let timed_out = at(&mut table, 10, Event::Elapse);
    assert_eq!(
        timed_out,
        [
            Command::Abort {
                attempt: AttemptId::new(0)
            },
            Command::Wake { at: Tick::new(11) }
        ]
    );
    let late = table.apply(FETCH, settled(0, Outcome::Succeeded), Tick::new(10));
    assert_eq!(
        late,
        Err(Error::StaleAttempt {
            current: None,
            presented: 0
        })
    );
    assert_eq!(
        at(&mut table, 11, Event::Elapse),
        [start(1), Command::Wake { at: Tick::new(21) }]
    );
}

#[test]
fn restart_supersedes_the_running_attempt_and_refuses_its_result_even_while_a_newer_runs() {
    let mut table = table(AsyncPolicy::once());
    at(&mut table, 0, waiter(1));
    assert_eq!(
        at(&mut table, 1, Event::Invalidate),
        [
            Command::Abort {
                attempt: AttemptId::new(0)
            },
            start(1)
        ]
    );
    let superseded = table.apply(FETCH, settled(0, Outcome::Succeeded), Tick::new(2));
    assert_eq!(
        superseded,
        Err(Error::StaleAttempt {
            current: Some(1),
            presented: 0
        })
    );
    assert_eq!(
        at(&mut table, 3, settled(1, Outcome::Succeeded)),
        [Command::Publish {
            attempt: AttemptId::new(1)
        }]
    );
    assert_eq!(
        table.serving(FETCH, Tick::new(3)).expect("serving"),
        Serving::Fresh
    );
}

#[test]
fn after_current_lets_the_attempt_publish_stale_then_starts_over() {
    let policy = AsyncPolicy {
        supersede: Supersede::AfterCurrent,
        ..AsyncPolicy::once()
    };
    let mut table = table(policy);
    at(&mut table, 0, waiter(1));
    assert_eq!(at(&mut table, 1, Event::Invalidate), []);
    let finished = at(&mut table, 2, settled(0, Outcome::Succeeded));
    assert_eq!(
        finished,
        [
            Command::Publish {
                attempt: AttemptId::new(0)
            },
            start(1)
        ]
    );
    assert_eq!(
        at(&mut table, 3, settled(1, Outcome::Succeeded)),
        [Command::Publish {
            attempt: AttemptId::new(1)
        }]
    );
    assert_eq!(table.phase(FETCH).expect("phase"), Phase::Ready);
}

#[test]
fn stale_value_is_served_only_within_the_revalidation_window() {
    let policy = AsyncPolicy {
        stale_while_revalidate: Some(span(5)),
        ..AsyncPolicy::once()
    };
    let mut table = table(policy);
    at(&mut table, 0, waiter(1));
    assert_eq!(
        table.serving(FETCH, Tick::new(0)).expect("serving"),
        Serving::Nothing
    );
    at(&mut table, 1, settled(0, Outcome::Succeeded));
    at(&mut table, 10, Event::Invalidate);
    assert_eq!(
        table.serving(FETCH, Tick::new(14)).expect("serving"),
        Serving::Stale
    );
    assert_eq!(
        table.serving(FETCH, Tick::new(15)).expect("serving"),
        Serving::Nothing
    );
    at(&mut table, 16, settled(1, Outcome::Succeeded));
    assert_eq!(
        table.serving(FETCH, Tick::new(16)).expect("serving"),
        Serving::Fresh
    );
}

#[test]
fn shared_attempt_survives_until_its_last_waiter_releases() {
    let mut table = table(AsyncPolicy::once());
    assert_eq!(at(&mut table, 0, waiter(1)), [start(0)]);
    assert_eq!(
        at(&mut table, 0, waiter(2)),
        [],
        "a second waiter shares the running attempt"
    );
    assert_eq!(
        at(
            &mut table,
            1,
            Event::Release {
                waiter: WaiterId::new(1)
            }
        ),
        []
    );
    assert!(matches!(
        table.phase(FETCH).expect("phase"),
        Phase::Running { .. }
    ));
    let last = at(
        &mut table,
        2,
        Event::Release {
            waiter: WaiterId::new(2),
        },
    );
    assert_eq!(
        last,
        [Command::Abort {
            attempt: AttemptId::new(0)
        }]
    );
    assert_eq!(table.phase(FETCH).expect("phase"), Phase::Cancelled);
    assert!(table
        .apply(FETCH, settled(0, Outcome::Succeeded), Tick::new(3))
        .is_err());
    assert_eq!(
        at(&mut table, 4, waiter(3)),
        [start(1)],
        "a new waiter starts a fresh attempt"
    );
}

#[test]
fn exported_records_hydrate_back_and_contradictory_records_are_refused() {
    let mut table = table(AsyncPolicy {
        timeout: Some(span(3)),
        ..AsyncPolicy::once()
    });
    at(&mut table, 0, waiter(1));
    let parts = table.export();
    let hydrated = ObligationTable::hydrate(parts.clone()).expect("hydrate");
    assert!(hydrated == table);

    let mut forged = parts.clone();
    forged[0].phase = Phase::Running {
        attempt: AttemptId::new(9),
        try_number: 1,
        deadline: Some(Tick::new(3)),
    };
    assert_eq!(
        ObligationTable::hydrate(forged),
        Err(Error::InvalidRecord { obligation: 7 })
    );
    let mut abandoned = parts.clone();
    abandoned[0].waiters.clear();
    assert_eq!(
        ObligationTable::hydrate(abandoned),
        Err(Error::InvalidRecord { obligation: 7 })
    );
    let twice = [parts.clone(), parts].concat();
    assert_eq!(
        ObligationTable::hydrate(twice),
        Err(Error::DuplicateObligation { obligation: 7 })
    );
}

#[test]
fn unknown_and_duplicate_obligations_are_refused() {
    let mut table = table(AsyncPolicy::once());
    assert_eq!(
        table.register(FETCH, AsyncPolicy::once()),
        Err(Error::DuplicateObligation { obligation: 7 })
    );
    let unknown = ObligationId::new(8);
    assert_eq!(
        table.apply(unknown, Event::Elapse, Tick::ZERO),
        Err(Error::UnknownObligation { obligation: 8 })
    );
    assert_eq!(table.remove(FETCH), Ok(Vec::new()));
}

#[test]
fn invalidating_an_idle_obligation_changes_nothing_and_still_hydrates() {
    let mut table = table(AsyncPolicy::once());
    assert_eq!(at(&mut table, 4, Event::Invalidate), []);
    assert_eq!(table.phase(FETCH).expect("phase"), Phase::Idle);
    let hydrated = ObligationTable::hydrate(table.export()).expect("hydrate");
    assert!(hydrated == table);
    assert_eq!(at(&mut table, 5, waiter(1)), [start(0)]);
}
