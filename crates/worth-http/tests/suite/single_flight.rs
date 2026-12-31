//! A single flight fetches once for every waiting caller, recovers from a
//! leader that panics, and refuses a forged need until its cooldown.
use super::bank::Test;
use std::num::NonZeroU32;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{atomic::AtomicUsize, atomic::Ordering, mpsc};
use worth_http::{SingleFlight, Unserved};
use worth_query_decl::Timestamp;
use worth_query_host::CancellationToken;
use worth_signal::{Backoff, FlightPolicy, RetryLimit, RetryPolicy, TickSpan};

fn span(micros: u64) -> TickSpan {
    TickSpan::new(micros).unwrap_or(TickSpan::ONE)
}

fn flight_with_wait(wait: std::time::Duration) -> SingleFlight<&'static str, &'static str> {
    SingleFlight::new(
        FlightPolicy {
            retry: RetryPolicy {
                limit: RetryLimit::Attempts(NonZeroU32::MIN.saturating_add(1)),
                backoff: Backoff::Fixed(span(5)),
            },
            max_age: span(1_000),
            stale: span(1_000),
            cooldown: span(20),
        },
        wait,
    )
}

fn flight() -> SingleFlight<&'static str, &'static str> {
    flight_with_wait(std::time::Duration::from_secs(5))
}

fn at(micros: i64) -> Timestamp {
    Timestamp::from_unix_micros(micros)
}

/// A token whose source is gone, so nothing ever cancels it.
fn never() -> CancellationToken {
    worth_query_host::CancellationSource::new().token()
}

#[test]
fn waiters_share_the_one_fetch_their_leader_runs() -> Test {
    let flight = flight();
    let fetches = AtomicUsize::new(0);
    let (started, leading) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let (flight, fetches) = (&flight, &fetches);
    std::thread::scope(|scope| -> Test {
        let leader = scope.spawn(move || {
            flight.get(
                &"issuer",
                at(0),
                |_| true,
                &never(),
                || {
                    fetches.fetch_add(1, Ordering::SeqCst);
                    started.send(()).map_err(drop)?;
                    released.recv().map_err(drop)?;
                    Ok::<_, ()>("keys")
                },
            )
        });
        leading.recv()?;
        let waiter = scope.spawn(|| flight.get(&"issuer", at(1), |_| true, &never(), || Err(())));
        release.send(())?;
        assert_eq!(leader.join().map_err(|_| "leader panicked")?, Ok("keys"));
        assert_eq!(waiter.join().map_err(|_| "waiter panicked")?, Ok("keys"));
        Ok(())
    })?;
    assert_eq!(
        fetches.load(Ordering::SeqCst),
        1,
        "the waiter never fetched"
    );
    Ok(())
}

#[test]
fn a_leader_that_panics_lands_failed_and_the_next_caller_recovers() -> Test {
    let flight = flight();
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        flight.get(
            &"issuer",
            at(0),
            |_| true,
            &never(),
            || -> Result<_, ()> { std::panic::resume_unwind(Box::new("transport panicked")) },
        )
    }));
    assert!(panicked.is_err());
    let backing_off = flight.get(&"issuer", at(1), |_| true, &never(), || Ok::<_, ()>("x"));
    assert_eq!(
        backing_off,
        Err(Unserved::Unavailable),
        "no caller wedges on the gone leader"
    );
    let recovered = flight.get(&"issuer", at(5), |_| true, &never(), || Ok::<_, ()>("keys"));
    assert_eq!(
        recovered,
        Ok("keys"),
        "the retry after backoff fetches afresh"
    );
    Ok(())
}

#[test]
fn a_forged_need_refetches_only_after_the_cooldown() -> Test {
    let flight = flight();
    let has = |kid: &'static str| move |keys: &&str| keys.contains(kid);
    let first = flight.get(&"issuer", at(0), has("a"), &never(), || Ok::<_, ()>("a"));
    assert_eq!(first, Ok("a"));
    let fetched = AtomicUsize::new(0);
    let forged = || {
        fetched.fetch_add(1, Ordering::SeqCst);
        Ok::<_, ()>("a")
    };
    let refused = flight.get(&"issuer", at(10), has("forged"), &never(), forged);
    assert_eq!(refused, Err(Unserved::Unsatisfied));
    assert_eq!(
        fetched.load(Ordering::SeqCst),
        0,
        "no fetch inside the cooldown"
    );
    let rotated = flight.get(&"issuer", at(20), has("b"), &never(), || Ok::<_, ()>("a,b"));
    assert_eq!(
        rotated,
        Ok("a,b"),
        "a rotated key is fetched once the cooldown passes"
    );
    Ok(())
}

#[test]
fn a_cancelled_caller_is_served_nothing() -> Test {
    let flight = flight();
    let source = worth_query_host::CancellationSource::new();
    source.cancel();
    let cancelled = flight.get(
        &"issuer",
        at(0),
        |_| true,
        &source.token(),
        || Ok::<_, ()>("x"),
    );
    assert_eq!(cancelled, Err(Unserved::Unavailable));
    Ok(())
}

#[test]
fn cancelled_waiter_wakes_before_the_refresh_finishes() -> Test {
    use std::time::Duration;
    let flight = &flight();
    assert_eq!(
        flight.get(&"issuer", at(0), |_| true, &never(), || Ok::<_, ()>("old")),
        Ok("old")
    );
    let source = worth_query_host::CancellationSource::new();
    let token = source.token();
    let (started, leading) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let (checked, waiting) = mpsc::channel();
    let (done, result) = mpsc::channel();
    std::thread::scope(|scope| -> Test {
        let leader = scope.spawn(move || {
            flight.get(
                &"issuer",
                at(1001),
                |_| true,
                &never(),
                || {
                    started.send(()).map_err(drop)?;
                    released
                        .recv_timeout(Duration::from_secs(3))
                        .map_err(drop)?;
                    Ok::<_, ()>("new")
                },
            )
        });
        leading.recv_timeout(Duration::from_secs(2))?;
        scope.spawn(move || {
            let answer = flight.get(
                &"issuer",
                at(1002),
                |_| {
                    let _checked = checked.send(());
                    false
                },
                &token,
                || Err(()),
            );
            let _done = done.send(answer);
        });
        waiting.recv_timeout(Duration::from_secs(2))?;
        source.cancel();
        let answer = result.recv_timeout(Duration::from_millis(40));
        release.send(())?;
        assert_eq!(leader.join().map_err(|_| "leader panicked")?, Ok("new"));
        assert_eq!(answer?, Err(Unserved::Unavailable));
        Ok(())
    })
}

#[test]
fn a_waiter_times_out_without_cancelling_the_leader() -> Test {
    let flight = flight_with_wait(std::time::Duration::from_millis(1));
    let (started, leading) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let flight = &flight;
    std::thread::scope(|scope| -> Test {
        let leader = scope.spawn(move || {
            flight.get(
                &"issuer",
                at(0),
                |_| true,
                &never(),
                || {
                    started.send(()).map_err(drop)?;
                    released
                        .recv_timeout(std::time::Duration::from_secs(5))
                        .map_err(drop)?;
                    Ok::<_, ()>("keys")
                },
            )
        });
        leading.recv()?;
        let result = flight.get(&"issuer", at(1), |_| true, &never(), || Err(()));
        release.send(())?;
        assert_eq!(result, Err(Unserved::Unavailable));
        assert_eq!(leader.join().map_err(|_| "leader panicked")?, Ok("keys"));
        Ok(())
    })
}
