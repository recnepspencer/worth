//! Edge graphs keep their own commit sequence and forward-only clock, and
//! an obligation pool times out, withdraws and recycles transient
//! requests without a stale answer reaching the next asker.
use worth_exec::Error as Stop;
use worth_signal::{
    AsyncPolicy, Batch, Command, Completion, EdgeGraph, ObligationPool, Serving, Signal, Tick,
    TickSpan,
};

fn pool() -> ObligationPool<&'static str> {
    ObligationPool::new(TickSpan::new(10))
}

#[test]
fn an_edge_graph_starts_a_demanded_request_without_a_reader() {
    let mut graph: EdgeGraph<i64> = EdgeGraph::new();
    let price = graph.add_input(10).unwrap();
    let quote = Signal::request(AsyncPolicy::once(), move |r| Ok(r.get(price)? * 2));
    let quote = graph.add_demanded(quote).unwrap();
    let report = graph.settle().unwrap();
    let [Command::Start {
        token, request: 20, ..
    }] = report.commands()
    else {
        panic!("a demanded request starts at its first settlement");
    };
    let mut batch = Batch::new();
    batch.complete(quote, token.clone(), Completion::Succeeded(25));
    let before = graph.commits();
    graph.commit_and_settle(batch).unwrap();
    assert_eq!(
        graph.commits(),
        before + 1,
        "each batch commits at the next sequence"
    );
    assert_eq!(graph.serving(quote).unwrap(), Serving::Ready(&25));
}

#[test]
fn edge_facades_are_shared_across_threads() {
    fn shared<T: Send + Sync>() {}
    shared::<EdgeGraph<i64>>();
    shared::<ObligationPool<i64>>();
    shared::<worth_signal::FlightTable<u8, i64>>();
}

#[test]
fn an_edge_graph_clock_never_moves_back() {
    let mut graph: EdgeGraph<i64> = EdgeGraph::new();
    graph.advance(Tick::new(50)).unwrap();
    graph.advance(Tick::new(20)).unwrap();
    assert_eq!(
        graph.clock(),
        Tick::new(50),
        "a lagging reading keeps the clock"
    );
}

#[test]
fn an_answer_lands_for_its_asker() {
    let mut pool = pool();
    let (asked, ticket, cancel) = pool.ask(Tick::new(100)).unwrap();
    assert_eq!(pool.serving(&asked).unwrap(), Serving::Loading);
    assert_eq!(
        pool.next_wake(),
        Some(Tick::new(110)),
        "the timeout runs from the ask"
    );
    pool.complete(Tick::new(105), ticket, Completion::Succeeded("done"))
        .unwrap();
    assert_eq!(pool.serving(&asked).unwrap(), Serving::Ready(&"done"));
    assert!(!cancel.is_cancelled());
    assert_eq!(pool.next_wake(), None);
}

#[test]
fn a_pool_without_a_timeout_waits_until_answered() {
    let mut pool = ObligationPool::new(None);
    let (asked, ticket, cancel) = pool.ask(Tick::new(1_000)).unwrap();
    assert_eq!(pool.serving(&asked).unwrap(), Serving::Loading);
    assert_eq!(pool.next_wake(), None, "nothing to time out");
    pool.advance(Tick::new(u64::MAX - 1)).unwrap();
    assert!(!cancel.is_cancelled(), "no tick ends the wait");
    pool.complete(Tick::new(1_001), ticket, Completion::Succeeded("done"))
        .unwrap();
    assert_eq!(pool.serving(&asked).unwrap(), Serving::Ready(&"done"));
}

#[test]
fn an_expired_request_times_out_its_token_and_drops_a_late_answer() {
    let mut pool = pool();
    let (asked, ticket, cancel) = pool.ask(Tick::new(0)).unwrap();
    pool.advance(Tick::new(9)).unwrap();
    assert!(!cancel.is_cancelled(), "the span is half-open");
    pool.advance(Tick::new(10)).unwrap();
    assert_eq!(cancel.stopped(), Some(Stop::TimedOut));
    assert_eq!(pool.serving(&asked).unwrap(), Serving::Failed);
    pool.complete(Tick::new(11), ticket, Completion::Succeeded("late"))
        .unwrap();
    assert_eq!(pool.serving(&asked).unwrap(), Serving::Failed);
}

#[test]
fn dropping_a_claim_cancels_at_once_and_frees_its_lane() {
    let mut pool = pool();
    let (first, stale, cancel) = pool.ask(Tick::new(0)).unwrap();
    drop(first);
    assert_eq!(
        cancel.stopped(),
        Some(Stop::Cancelled),
        "no turn is needed to cancel"
    );
    // The next asker reuses the lane the first left.
    let (second, ticket, _) = pool.ask(Tick::new(1)).unwrap();
    pool.complete(Tick::new(2), stale, Completion::Succeeded("stale"))
        .unwrap();
    assert_eq!(
        pool.serving(&second).unwrap(),
        Serving::Loading,
        "a stale answer is dropped"
    );
    pool.complete(Tick::new(3), ticket, Completion::Succeeded("fresh"))
        .unwrap();
    assert_eq!(pool.serving(&second).unwrap(), Serving::Ready(&"fresh"));
}

#[test]
fn concurrent_asks_expire_independently() {
    let mut pool = pool();
    let (early, _, early_cancel) = pool.ask(Tick::new(0)).unwrap();
    let (late, late_ticket, late_cancel) = pool.ask(Tick::new(5)).unwrap();
    assert_eq!(pool.next_wake(), Some(Tick::new(10)));
    pool.advance(Tick::new(10)).unwrap();
    assert!(early_cancel.is_cancelled() && !late_cancel.is_cancelled());
    assert_eq!(pool.serving(&early).unwrap(), Serving::Failed);
    assert_eq!(pool.next_wake(), Some(Tick::new(15)));
    pool.complete(Tick::new(12), late_ticket, Completion::Succeeded("late"))
        .unwrap();
    assert_eq!(pool.serving(&late).unwrap(), Serving::Ready(&"late"));
}

#[test]
fn launch_failure_leaves_nothing_running() {
    use worth_signal::{Error, JobEnd, JobStanding, LatestJob};
    let mut jobs = LatestJob::<_, u64>::new();
    let now = Tick::new(1);
    let mut failed_stop = None;
    assert!(jobs
        .want(now, "A", |_, stop| {
            failed_stop = Some(stop);
            Err(Error::AttemptExhausted)
        })
        .is_err());
    assert!(failed_stop.unwrap().is_cancelled());
    assert_eq!(jobs.standing().unwrap(), Some((&"A", JobStanding::Failed)));
    jobs.want(now, "A", |_, _| Err(Error::AttemptExhausted))
        .unwrap();
    let mut started = None;
    jobs.again(now, |ticket, stop| {
        started = Some((ticket, stop));
        Ok::<_, Error>(())
    })
    .unwrap();
    let (ticket, stop) = started.unwrap();
    assert_eq!(jobs.standing().unwrap(), Some((&"A", JobStanding::Running)));
    jobs.finish(
        now,
        ticket,
        JobEnd::Stopped(worth_exec::ExecutionStop::TimedOut),
    )
    .unwrap();
    assert_eq!(
        jobs.standing().unwrap(),
        Some((
            &"A",
            JobStanding::Stopped(worth_exec::ExecutionStop::TimedOut)
        ))
    );
    jobs.withdraw();
    assert!(stop.is_cancelled());
    assert!(jobs.standing().unwrap().is_none());
}

#[test]
fn a_superseded_ticket_cannot_end_the_next_attempt_at_the_same_key() {
    use worth_signal::{Error, JobEnd, JobStanding, LatestJob};
    let now = Tick::new(0);
    let mut jobs = LatestJob::new();
    let mut launches = Vec::new();
    for key in ["A", "B", "A"] {
        jobs.want(now, key, |ticket, stop| {
            launches.push((ticket, stop));
            Ok::<_, Error>(())
        })
        .unwrap();
    }
    let [(first, old), (second, other), (last, current)]: [_; 3] = launches
        .try_into()
        .unwrap_or_else(|_| panic!("three launches"));
    assert!(old.is_cancelled() && other.is_cancelled() && !current.is_cancelled());
    jobs.finish(now, first, JobEnd::Answered(1)).unwrap();
    jobs.finish(now, second, JobEnd::Failed).unwrap();
    assert_eq!(jobs.standing().unwrap(), Some((&"A", JobStanding::Running)));
    jobs.finish(now, last, JobEnd::Answered(3)).unwrap();
    assert_eq!(
        jobs.standing().unwrap(),
        Some((&"A", JobStanding::Answered(&3)))
    );
}
