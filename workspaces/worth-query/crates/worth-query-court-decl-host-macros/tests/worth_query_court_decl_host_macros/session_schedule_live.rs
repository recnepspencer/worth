//! A live view follows its rule's clock: a fired occurrence delivers its commit
//! before the timer that fired it.
use std::sync::Arc;

use worth_query_host::facade::{
    forks::ForkSpec, primary_graph::ObservationPolicy, BridgeConditionalCausalObservation,
    SessionLiveCause, SessionLiveClock, SessionLiveClockDenial, SessionScheduleDenial,
    WorthQueryTypedLiveSubscription,
};
use worth_query_host::Session;

use super::refusals::UninstalledRecurrence;
use super::*;

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(schema = Schema, context = Context, namespace = NAMESPACE, member,
    result = RuleRow, public = true, root = Rule, scope = RuleIdentityRecord::COL.id, root_path(Rules),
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
                &home.desktop_clock::<Recurrence>().unwrap(),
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

#[test]
fn a_live_view_refuses_another_homes_clock_without_consuming_its_timer() {
    let clock = WorthQueryAdmissionClock::system();
    let receiving_home = Home::open_memory(config(&clock)).unwrap();
    let issuing_home = Home::open_memory(config(&clock)).unwrap();
    let receiving = receiving_home.local_session(owner(), &clock).unwrap();
    let issuing = issuing_home.local_session(owner(), &clock).unwrap();
    assert_eq!(
        receiving.branch().occurrence_ordinal(),
        issuing.branch().occurrence_ordinal()
    );
    assert_clock_affinity(
        &receiving,
        &issuing,
        &issuing_home.desktop_clock::<Recurrence>().unwrap(),
    );
}

#[test]
fn a_fork_live_view_refuses_its_parent_clock_without_consuming_its_timer() {
    let clock = WorthQueryAdmissionClock::system();
    let home = Home::open_memory(config(&clock)).unwrap();
    let parent = home.local_session(owner(), &clock).unwrap();
    let sandbox = parent
        .branches()
        .fork_environment(ForkSpec::sandbox("live-clock-affinity"))
        .unwrap();
    let fork = sandbox
        .session(&parent.current_principal(), &parent.fresh_scope())
        .unwrap();
    assert_ne!(fork.branch(), parent.branch());
    assert_clock_affinity(&fork, &parent, &home.desktop_clock::<Recurrence>().unwrap());
}

fn assert_clock_affinity(
    receiving: &Session<'_, Program>,
    issuing: &Session<'_, Program>,
    clock: &worth_query_host::facade::temporal_contribution::WorthQueryDesktopClockHandle<Clock>,
) {
    let query = || WatchRules { hub: "hub".into() };
    let mut receiving_view = receiving.subscribe(query()).unwrap();
    let mut issuing_view = issuing.subscribe(query()).unwrap();
    let observation = issuing
        .live()
        .observe(ObservationPolicy::meaningful_change());
    let timer = observation.subscribe_clock::<Recurrence>().unwrap();
    let control = observation.subscribe_clock::<Recurrence>().unwrap();
    let fired = issuing
        .schedule()
        .catch_up_until::<Recurrence>(
            clock,
            WorthQueryClockCoordinate::from_nanoseconds(10),
            WorthQueryTemporalCatchUpPolicy::bounded(1).unwrap(),
        )
        .unwrap();
    assert_eq!(fired.fired(), 1);
    drop(fired);
    assert!(matches!(
        issuing_view.refresh(issuing).unwrap(),
        Some([row]) if row.fired == 1
    ));

    assert!(matches!(
        receiving_view.refresh_with_clock(receiving, &timer),
        Err(SessionLiveClockDenial::ForeignClock)
    ));
    assert!(matches!(
        receiving_view.refresh_with_clock(issuing, &timer),
        Err(SessionLiveClockDenial::ForeignView)
    ));
    assert_eq!(receiving_view.current().unwrap()[0].fired, 0);
    assert!(receiving_view.acknowledged_resume_basis().is_none());

    let expected = drain_timer(&mut issuing_view, issuing, &control);
    assert!(!expected.is_empty(), "the wake queued timer observations");
    let actual = drain_timer(&mut issuing_view, issuing, &timer);
    assert_eq!(actual.len(), expected.len());
    for ((sequence, observation), (expected_sequence, expected_observation)) in
        actual.iter().zip(&expected)
    {
        assert_eq!(sequence, expected_sequence);
        assert!(observation.same_observation(expected_observation));
    }
}

fn drain_timer(
    view: &mut WorthQueryTypedLiveSubscription<'_, Schema, WatchRules>,
    session: &Session<'_, Program>,
    timer: &SessionLiveClock,
) -> Vec<(u64, Arc<BridgeConditionalCausalObservation>)> {
    let mut deliveries = Vec::new();
    while let Some(cause) = view.refresh_with_clock(session, timer).unwrap() {
        let SessionLiveCause::Timer(batch) = cause else {
            panic!("the commit has already been delivered");
        };
        for delivery in batch.deliveries() {
            deliveries.push((delivery.sequence(), delivery.cause().clone()));
        }
        assert!(
            deliveries.len() < 16,
            "timer delivery must advance the cursor"
        );
    }
    deliveries
}

#[test]
fn closing_a_home_releases_its_live_signal_clock() {
    let clock = WorthQueryAdmissionClock::system();
    let directory = TestDirectory::new("live-clock-release");
    for home in [
        Home::open_memory(config(&clock)).unwrap(),
        Home::open_directory(directory.path(), config(&clock)).unwrap(),
    ] {
        let watch = home
            .local_session(owner(), &clock)
            .unwrap()
            .live()
            .observe(ObservationPolicy::meaningful_change())
            .subscribe_clock::<Recurrence>()
            .unwrap();
        assert!(watch.check_open().is_ok());

        home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();

        assert!(matches!(
            watch.check_open(),
            Err(SessionLiveClockDenial::BranchClosed)
        ));
    }
}

#[test]
fn retiring_a_named_branch_closes_its_watch_while_history_is_retained() {
    use worth_query_host::facade::{
        branches::{BranchDenial, BranchName},
        product::{
            WorthQueryApplicationProductBranchCleanupDenial,
            WorthQueryApplicationProductBranchCloseDenial,
            WorthQueryProductBranchOwnerCleanupDenial,
        },
    };

    let clock = WorthQueryAdmissionClock::system();
    let directory = TestDirectory::new("branch-clock-release");
    for home in [
        Home::open_memory(config(&clock)).unwrap(),
        Home::open_directory(directory.path(), config(&clock)).unwrap(),
    ] {
        let session = home.local_session(owner(), &clock).unwrap();
        let branches = session.branches();
        let name = BranchName::new("retiring").unwrap();
        let main = session.branch();
        let revision = branches.observe(main).unwrap().revision();
        let side = branches
            .create_branch(main, &name, revision)
            .unwrap()
            .branch();
        let main_watch = session
            .live()
            .observe(ObservationPolicy::meaningful_change())
            .subscribe_clock::<Recurrence>()
            .unwrap();
        let side_session = session.clone().on_branch(side);
        let pinned = side_session.pin_snapshot().unwrap();
        let side_watch = side_session
            .live()
            .observe(ObservationPolicy::meaningful_change())
            .subscribe_clock::<Recurrence>()
            .unwrap();

        let Err(BranchDenial::Close(cause)) = branches.delete_branch(&name) else {
            panic!("the pinned read must defer physical cleanup");
        };
        let WorthQueryApplicationProductBranchCloseDenial::OwnerCleanupPending(pending) = *cause
        else {
            panic!("World did not retire the branch");
        };
        assert!(matches!(
            pending.denial(),
            WorthQueryApplicationProductBranchCleanupDenial::Product(
                WorthQueryProductBranchOwnerCleanupDenial::WorldHistoryStillRetained
            )
        ));
        assert!(branches.branch(&name).unwrap().is_none());
        assert!(matches!(
            side_watch.check_open(),
            Err(SessionLiveClockDenial::BranchClosed)
        ));
        assert!(main_watch.check_open().is_ok());
        drop(pinned);
        pending
            .into_cleanup()
            .retry()
            .expect("a closed clock leaves no World history hold");
    }
}

#[test]
fn discarding_a_preview_closes_its_live_signal_clock() {
    use worth_query_host::facade::{
        product::WorthQueryApplicationProductBranchCloseDenial, PreviewMode,
        WorthQueryApplicationHome, WorthQueryPreviewDiscardDenial,
    };

    let clock = WorthQueryAdmissionClock::system();
    let directory = TestDirectory::new("preview-clock-release");
    for home in [
        WorthQueryApplicationHome::open_memory(config(&clock)).unwrap(),
        WorthQueryApplicationHome::open_directory(directory.path(), config(&clock)).unwrap(),
    ] {
        let preview = home
            .fork_preview("clock-preview", PreviewMode::RelationalOnly)
            .unwrap();
        let session = home
            .local_session(owner(), &clock)
            .unwrap()
            .on_branch(preview.branch().unwrap());
        let pin = session.pin_snapshot().unwrap();
        let watch = session
            .live()
            .observe(ObservationPolicy::meaningful_change())
            .subscribe_clock::<Recurrence>()
            .unwrap();
        assert!(watch.check_open().is_ok());

        let failure = preview.discard(&home).unwrap_err();
        assert!(matches!(
            failure.denial(),
            WorthQueryPreviewDiscardDenial::Close(
                WorthQueryApplicationProductBranchCloseDenial::OwnerCleanupPending(_)
            )
        ));
        assert!(matches!(
            watch.check_open(),
            Err(SessionLiveClockDenial::BranchClosed)
        ));
        drop(pin);
    }
}
