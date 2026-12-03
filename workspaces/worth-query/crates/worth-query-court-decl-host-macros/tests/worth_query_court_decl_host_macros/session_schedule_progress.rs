//! Durable catch-up progress under the Session and its Home clock authority.
use super::*;

#[test]
fn schedule_catches_up_missed_occurrences_once_across_directory_reopen() {
    use RuleLifecycle::{Active, Completed};
    use WorthQueryTemporalCatchUpStatus::{CaughtUp, StepLimitReached};
    let directory = TestDirectory::new("catch-up");
    let clock = WorthQueryAdmissionClock::system();
    for (steps, status, fired, expected) in [
        (1, StepLimitReached, 1, (2, 20, 1, Active)),
        (4, CaughtUp, 2, (4, 30, 3, Completed)),
        (4, CaughtUp, 0, (4, 30, 3, Completed)),
    ] {
        let home = Home::open_directory(directory.path(), config(&clock))
            .expect("open the recurring-rule Directory Home");
        let session = home.local_session(owner(), &clock).unwrap();
        let query = ReadRules { hub: "hub".into() };
        let before = session.query_result(query.clone()).unwrap();
        let version = before.receipt().inspect().basis().version();
        drop(before);
        let schedule = session.schedule();
        let policy = WorthQueryTemporalCatchUpPolicy::bounded(steps).unwrap();
        let now = WorthQueryClockCoordinate::from_nanoseconds(35);
        let report = schedule
            .catch_up_until::<Recurrence>(&home.desktop_clock::<Recurrence>().unwrap(), now, policy)
            .unwrap();
        assert_eq!(report.status(), &status);
        assert_eq!(report.fired(), fired);
        let after = session.query_result(query).unwrap();
        let native_version = after.receipt().inspect().basis().version();
        assert_eq!(native_version, version + fired as u64);
        let [row]: [RuleRow; 1] = after.into_rows().try_into().unwrap();
        assert_eq!((row.revision, row.due, row.fired, row.lifecycle), expected);
        drop(report);
        home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
    }
}

#[test]
fn the_caller_is_readmitted_before_every_catch_up_step() {
    let time = WorthQueryAdmissionTimeController::new().unwrap();
    time.hold();
    let clock = time.clock();
    let directory = TestDirectory::new("principal-expires-between-wakes");
    for path in [None, Some(directory.path())] {
        let config = refusals::config_with_expiry(&clock, Some(time.clone()));
        let home = match path {
            Some(path) => Home::<Program>::open_directory(path, config).unwrap(),
            None => Home::<Program>::open_memory(config).unwrap(),
        };
        let local = LocalPrincipal::new(
            owner().identity().clone(),
            LocalAudience,
            LocalMethod,
            Duration::from_secs(2),
        )
        .unwrap();
        let issuing = home.local_session(local, &clock).unwrap();
        let session = home.session(issuing.principal());
        let authority = home.desktop_clock::<Recurrence>().unwrap();
        let report = session
            .schedule()
            .catch_up_until::<Recurrence>(
                &authority,
                WorthQueryClockCoordinate::from_nanoseconds(35),
                WorthQueryTemporalCatchUpPolicy::bounded(4).unwrap(),
            )
            .unwrap();
        assert_eq!(report.fired(), 1);
        assert!(
            matches!(
                report.status(),
                WorthQueryTemporalCatchUpStatus::StepRefused(cause)
                    if matches!(cause.as_ref(), WorthQueryTemporalCatchUpDenial::AuthenticationExpired)
            ),
            "{report:?}"
        );
        let operator = home.local_session(owner(), &clock).unwrap();
        let [record]: [RuleRow; 1] = operator
            .query(ReadRules { hub: "hub".into() })
            .unwrap()
            .try_into()
            .unwrap();
        assert_eq!((record.fired, record.due), (1, 20));
        drop((operator, report, session, issuing));
        home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
    }
}

#[test]
fn clock_authority_and_pump_admission_precede_any_home_clock_change() {
    use worth_query_host::facade::SessionScheduleDenial;

    let clock = WorthQueryAdmissionClock::system();
    let home = Home::<Program>::open_memory(config(&clock)).unwrap();
    let foreign = Home::<Program>::open_memory(config(&clock)).unwrap();
    let session = home.local_session(owner(), &clock).unwrap();
    let authority = home.desktop_clock::<Recurrence>().unwrap();
    let foreign_authority = foreign.desktop_clock::<Recurrence>().unwrap();
    let before = authority.current_time().nanoseconds();
    let sequence = authority.last_sequence();
    let target = || WorthQueryClockCoordinate::from_nanoseconds(35);
    let policy = WorthQueryTemporalCatchUpPolicy::bounded(1).unwrap();

    assert!(matches!(
        session
            .schedule()
            .catch_up_until::<Recurrence>(&foreign_authority, target(), policy),
        Err(SessionScheduleDenial::CatchUp(
            WorthQueryTemporalCatchUpDenial::ForeignClockHandle
        ))
    ));
    let refused = session
        .clone()
        .on_branch(foreign.active_branch())
        .schedule()
        .catch_up_until::<Recurrence>(&authority, target(), policy);
    assert!(
        matches!(
            refused,
            Err(SessionScheduleDenial::CatchUp(
                WorthQueryTemporalCatchUpDenial::BranchSelection(_)
            ))
        ),
        "{refused:?}"
    );
    // The serving branch exists, so a point observation alone can find it.
    // The funded pump must be able to admit it before the clock can move.
    let limited = session
        .clone()
        .with_budget(worth_foundational::facade::ExecutionBudget::new(
            std::num::NonZeroUsize::MIN,
            None,
            Some(1),
        ));
    let refused = limited
        .schedule()
        .catch_up_until::<Recurrence>(&authority, target(), policy)
        .expect("the bounded pump reports its resource stop");
    assert_eq!(
        refused.status(),
        &WorthQueryTemporalCatchUpStatus::BudgetExhausted
    );
    assert_eq!(refused.steps_executed(), 0);
    assert_eq!(
        (
            authority.current_time().nanoseconds(),
            authority.last_sequence()
        ),
        (before, sequence)
    );
}

#[test]
fn seeded_clock_admission_preserves_the_recorded_home_coordinate() {
    use crate::auth_trace::{seeds, Row};
    let time = WorthQueryAdmissionTimeController::new().unwrap();
    time.hold();
    let clock = time.clock();
    let home = Home::<Program>::open_memory(config(&clock)).unwrap();
    let foreign = Home::<Program>::open_memory(config(&clock)).unwrap();
    let authority = home.desktop_clock::<Recurrence>().unwrap();
    let foreign_authority = foreign.desktop_clock::<Recurrence>().unwrap();
    seeds("clock", |_, choice| {
        let issuing = home.local_session(owner(), &clock).unwrap();
        let mut session = home.session(issuing.principal());
        let clock_allowed = choice != 1;
        let eligible = choice != 2;
        let expired = choice == 3;
        if !eligible {
            session = session.on_branch(foreign.active_branch());
        }
        if expired {
            time.advance(Duration::from_secs(61)).unwrap();
        }
        let before = authority.current_time().nanoseconds();
        let target = before + 1;
        let handle = if clock_allowed {
            &authority
        } else {
            &foreign_authority
        };
        let report = session.schedule().catch_up_until::<Recurrence>(
            handle,
            WorthQueryClockCoordinate::from_nanoseconds(target),
            WorthQueryTemporalCatchUpPolicy::bounded(1).unwrap(),
        );
        let accepted = report.is_ok();
        let after = authority.current_time().nanoseconds();
        assert_eq!(
            accepted,
            clock_allowed && eligible && !expired,
            "{report:?}"
        );
        assert_eq!(after, if accepted { target } else { before });
        let mut rows = vec![Row {
            took: "ObserveClock",
            before,
            ..Row::default()
        }];
        if expired {
            rows.push(Row {
                took: "Expire",
                ..Row::default()
            });
        }
        rows.push(Row {
            took: "CatchUp",
            accepted,
            clock_allowed,
            eligible,
            before,
            after,
            target,
            ..Row::default()
        });
        rows
    });
}
