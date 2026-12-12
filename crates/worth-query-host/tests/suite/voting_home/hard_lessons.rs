//! Failures other consensus systems met in production, replayed here.
use super::*;

fn flag(on: bool) -> (Arc<AtomicBool>, Arc<AtomicBool>) {
    let f = Arc::new(AtomicBool::new(on));
    (f.clone(), f)
}
fn leaders(world: &World) -> Vec<usize> {
    (0..3)
        .filter(|i| world.nodes[*i].leader().is_ok())
        .collect()
}

/// Node 1 followed node 0, then missed its newest commit.
fn behind_by_one() -> (World, Arc<AtomicBool>) {
    let (lag, behind) = flag(false);
    let world = World::network(None, move |i, j| {
        !((i == 1 || j == 1) && behind.load(Ordering::Acquire))
    });
    let a = &world.nodes[0];
    a.synchronize().unwrap();
    lag.store(true, Ordering::Release);
    enroll(&a.leader().unwrap(), "operator");
    (world, lag)
}

/// The preferred handoff target is behind. A healthy, current member exists.
#[test]
fn drain_reaches_a_current_member_when_the_first_one_lags() {
    let (world, lag) = behind_by_one();
    let a = &world.nodes[0];
    lag.store(false, Ordering::Release);
    assert!(
        world.nodes[1].status().unwrap().store.last_durable.lsn
            < world.nodes[2].status().unwrap().store.last_durable.lsn
    );
    assert_eq!(a.drain().unwrap(), worth_query_host::DrainStatus::Drained);
    assert_eq!(leaders(&world), [2], "drain reported success");
}

/// A leader that hears its peers but cannot reach them.
#[test]
fn a_leader_with_dead_outbound_links_serves_nothing_and_is_replaced() {
    let (cut, dead) = flag(false);
    let world = World::network(None, move |i, _| !(i == 0 && dead.load(Ordering::Acquire)));
    let [a, b, _] = &world.nodes;
    let actor = enroll(&a.leader().unwrap(), "operator");
    let session = a.session(actor).unwrap();
    a.synchronize().unwrap();
    cut.store(true, Ordering::Release);
    assert!(session.pin().is_err());
    assert!(a.leader().is_err());
    world.elect(1);
    let row = ticket(&b.session(actor).unwrap());
    assert!(session.pin().is_err());
    assert_eq!(leaders(&world), [1]);
    cut.store(false, Ordering::Release);
    b.synchronize().unwrap();
    assert!(session.pin().is_err());
    world.elect(0);
    assert!(a.session(actor).unwrap().pin().unwrap().row(row).is_ok());
}

#[test]
fn drain_without_a_reachable_successor_stops_locally_and_reports_it() {
    let world = World::new();
    world.offline.store(true, Ordering::Release);
    let a = &world.nodes[0];
    assert_eq!(
        a.drain().unwrap(),
        worth_query_host::DrainStatus::NoSuccessor
    );
    assert!(!a.status().unwrap().store.leader);
}

// Pre-vote is deferred. A failed higher-term campaign can interrupt
// service. Its candidate still cannot lead or displace committed data.
#[test]
fn a_member_with_dead_outbound_links_cannot_win_or_replace_history() {
    let world = World::network(None, |i, _| i != 2);
    let [a, _, c] = &world.nodes;
    let actor = enroll(&a.leader().unwrap(), "operator");
    a.synchronize().unwrap();
    for _ in 0..4 {
        assert_eq!(c.campaign().unwrap(), CampaignStatus::Unavailable);
    }
    assert!(c.leader().is_err());
    let _probe = a.leader();
    for _ in 0..6 {
        if a.campaign().unwrap() == CampaignStatus::Ready {
            a.session(actor).unwrap().pin().unwrap();
            return;
        }
    }
    panic!("current member could not recover");
}

#[test]
fn a_lagging_candidate_cannot_win_against_current_members() {
    let (world, lag) = behind_by_one();
    lag.store(false, Ordering::Release);
    assert_eq!(
        world.nodes[1].campaign().unwrap(),
        CampaignStatus::Unavailable
    );
    assert!(world.nodes[1].leader().is_err());
    world.elect(0);
    assert_eq!(leaders(&world), [0]);
}

/// The leader's clock was a year ahead before it failed.
#[test]
fn one_wrong_clock_does_not_freeze_time_for_its_successors() {
    const YEAR: Duration = Duration::from_secs(365 * 86_400);
    let world = World::new();
    let [a, b, _] = &world.nodes;
    a.synchronize().unwrap();
    let before = a.status().unwrap().store;
    world.clocks[0].advance(YEAR).unwrap();
    assert!(matches!(a.leader(),Err(Error::Store(e)) if *e==worth_store::Error::ClockAhead));
    assert_eq!(a.status().unwrap().store.last_durable, before.last_durable);
    world.offline.store(true, Ordering::Release);
    world.elect(1);
    let home = b.leader().unwrap();
    let first = home.clock().unwrap();
    for clock in &world.clocks[1..] {
        clock.advance(Duration::from_secs(3600)).unwrap();
    }
    let later = home.clock().unwrap();
    assert!(
        later > first,
        "an hour passed on the new leader, its clock stayed at {first:?}"
    );
}
