//! A live view follows its rule's clock: a fired occurrence delivers its commit
//! before the timer that fired it.
use worth_query_host::facade::{
    primary_graph::ObservationPolicy, SessionLiveCause, SessionLiveClockDenial,
    SessionScheduleDenial,
};

use super::refusals::UninstalledRecurrence;
use super::*;

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(schema = Schema, context = Context, namespace = NAMESPACE, member,
    result = RuleRow, root = Rule, scope = Id, root_path(Rules),
    order_by(RuleRow::id(), Ascending), live = whole_result, limits = 4)]
pub(super) struct WatchRules {
    #[worth_query(scope)]
    hub: String,
}

fn follow_the_clock(home: Home<Program>, clock: &WorthQueryAdmissionClock) {
    let session = home.local_session(owner(), clock).unwrap();
    let observation = session
        .live()
        .observe(ObservationPolicy::meaningful_change());
    let mut rules = observation
        .subscribe(WatchRules { hub: "hub".into() })
        .unwrap();
    let timer = observation.subscribe_clock::<Recurrence>().unwrap();
    assert!(rules
        .refresh_with_clock(&session, &timer)
        .unwrap()
        .is_none());

    for (now, fired) in [(10, 1), (20, 2)] {
        let report = session
            .schedule()
            .catch_up_until::<Recurrence>(
                WorthQueryClockCoordinate::from_nanoseconds(now),
                WorthQueryTemporalCatchUpPolicy::bounded(1).unwrap(),
            )
            .unwrap();
        assert_eq!(report.fired(), 1);
        drop(report);

        let cause = rules.refresh_with_clock(&session, &timer).unwrap();
        let Some(SessionLiveCause::Commit([row])) = cause else {
            panic!("the occurrence's commit comes first");
        };
        assert_eq!(row.fired, fired);
        let mut timers = 0;
        while let Some(cause) = rules.refresh_with_clock(&session, &timer).unwrap() {
            assert!(
                matches!(cause, SessionLiveCause::Timer(_)),
                "one commit is delivered once"
            );
            timers += 1;
            assert!(timers < 16, "acknowledged timers are not redelivered");
        }
        assert!(timers > 0, "the timer that fired the commit follows it");
    }

    assert!(matches!(
        observation.subscribe_clock::<UninstalledRecurrence>(),
        Err(SessionLiveClockDenial::Schedule(
            SessionScheduleDenial::TemporalBindingNotInstalled
        ))
    ));
    drop((rules, timer));
    drop(session);
    home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
}

#[test]
fn a_memory_live_view_delivers_a_fired_commit_before_its_timer() {
    let clock = WorthQueryAdmissionClock::system();
    follow_the_clock(Home::open_memory(config(&clock)).unwrap(), &clock);
}

#[test]
fn a_directory_live_view_delivers_a_fired_commit_before_its_timer() {
    let directory = TestDirectory::new("live-clock");
    let clock = WorthQueryAdmissionClock::system();
    follow_the_clock(
        Home::open_directory(directory.path(), config(&clock)).unwrap(),
        &clock,
    );
}
