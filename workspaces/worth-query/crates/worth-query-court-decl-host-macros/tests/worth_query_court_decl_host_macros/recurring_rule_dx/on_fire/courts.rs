//! Observe the authored domain effects and rule progress at a shared commit.
use super::*;
use crate::test_directory::TestDirectory;
use worth_query_host::facade::{
    temporal_contribution::{
        WorthQueryTemporalCatchUpPolicy, WorthQueryTemporalCatchUpStatus,
        WorthQueryTemporalInvocationFailureKind, WorthQueryTemporalOccurrenceRefusalKind,
    },
    DEFAULT_HOST_EXECUTION_POLICY,
};

type Session<'home> = worth_query_host::facade::WorthQueryHostSession<'home, Schema, Program>;

fn observe(
    session: &Session<'_>,
    expected: (u64, u64, u64, WorthQueryRecurringLifecycle),
    due_times: &[u64],
) -> u64 {
    let snapshot = session
        .pin_snapshot()
        .expect("pin the rule and linked tasks together");
    let [rule]: [RuleView; 1] = snapshot
        .query(ReadRules { hub: "hub".into() })
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(
        (rule.revision, rule.due_ns, rule.fired_count, rule.lifecycle),
        expected
    );
    let tasks = snapshot
        .query(ReadTasks {
            project: "project".into(),
        })
        .unwrap();
    assert_eq!(
        tasks
            .iter()
            .map(|row| row.occurrence_due_ns)
            .collect::<Vec<_>>(),
        due_times,
    );
    snapshot.selected_commit().ordinal()
}

#[test]
fn unqualified_callbacks_resolve_despite_generated_locals_with_the_same_names() {
    let clock = WorthQueryAdmissionClock::system();
    let home = Home::<Program>::open_memory(config(&clock, Some(true))).unwrap();
    let session = home.local_session(owner(), &clock).unwrap();
    let report = session
        .schedule()
        .catch_up_until::<Recurrence>(
            &home.desktop_clock::<Recurrence>().unwrap(),
            WorthQueryClockCoordinate::from_nanoseconds(10),
            WorthQueryTemporalCatchUpPolicy::bounded(1).unwrap(),
        )
        .unwrap();

    assert_eq!(report.fired(), 1);
    observe(
        &session,
        (2, 20, 1, WorthQueryRecurringLifecycle::Active),
        &[10],
    );
    drop(session);
    home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
}

#[test]
fn catch_up_commits_one_linked_task_with_each_rule_advance_on_both_media() {
    use WorthQueryRecurringLifecycle::{Active, Completed};
    use WorthQueryTemporalCatchUpStatus::{CaughtUp, StepLimitReached};
    let clock = WorthQueryAdmissionClock::system();
    let directory = TestDirectory::new("recurring-fire");
    for path in [None, Some(directory.path())] {
        let open = || match path {
            Some(path) => {
                Home::<Program>::open_directory(path, config(&clock, Some(true))).unwrap()
            }
            None => Home::<Program>::open_memory(config(&clock, Some(true))).unwrap(),
        };
        let mut home = open();
        {
            let session = home.local_session(owner(), &clock).unwrap();
            let mut previous = observe(&session, (1, 10, 0, Active), &[]);
            for (status, expected, tasks) in [
                (StepLimitReached, (2, 20, 1, Active), &[10][..]),
                (CaughtUp, (3, 30, 2, Active), &[10, 20][..]),
            ] {
                let report = session
                    .schedule()
                    .catch_up_until::<Recurrence>(
                        &home.desktop_clock::<Recurrence>().unwrap(),
                        WorthQueryClockCoordinate::from_nanoseconds(25),
                        WorthQueryTemporalCatchUpPolicy::bounded(1).unwrap(),
                    )
                    .unwrap();
                assert_eq!(
                    (report.status(), report.fired()),
                    (&status, 1),
                    "{report:?}"
                );
                let commit = observe(&session, expected, tasks);
                assert_eq!(commit, previous + 1, "the task and rule share one commit");
                previous = commit;
            }
        }
        if path.is_some() {
            home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
            home = open();
        }
        let session = home.local_session(owner(), &clock).unwrap();
        let before = observe(&session, (3, 30, 2, Active), &[10, 20]);
        for (now, fired) in [(25, 0), (45, 2), (45, 0)] {
            let report = session
                .schedule()
                .catch_up_until::<Recurrence>(
                    &home.desktop_clock::<Recurrence>().unwrap(),
                    WorthQueryClockCoordinate::from_nanoseconds(now),
                    WorthQueryTemporalCatchUpPolicy::bounded(4).unwrap(),
                )
                .unwrap();
            assert_eq!((report.status(), report.fired()), (&CaughtUp, fired));
        }
        let after = observe(&session, (5, 40, 4, Completed), &[10, 20, 30, 40]);
        assert_eq!(after - before, 2);
        drop(session);
        home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
    }
}

#[test]
fn callback_refusals_preserve_the_domain_reason_and_commit_nothing_on_both_media() {
    use WorthQueryRecurringLifecycle::Active;
    use WorthQueryTemporalCatchUpStatus::OperationRefused;
    use WorthQueryTemporalInvocationFailureKind::{InvocationRejected, ProjectionRejected};
    use WorthQueryTemporalOccurrenceRefusalKind::{ContextUnresolved, EffectRefused};

    let clock = WorthQueryAdmissionClock::system();
    for (project, refusal_kind, invocation_kind, code, message) in [
        (
            None,
            ContextUnresolved,
            ProjectionRejected,
            "project_missing",
            "Missing project alpha.",
        ),
        (
            Some(false),
            EffectRefused,
            InvocationRejected,
            "project_closed",
            "This project does not accept tasks.",
        ),
    ] {
        let directory = TestDirectory::new(code);
        let open_directory =
            || Home::<Program>::open_directory(directory.path(), config(&clock, project)).unwrap();
        let mut original_commit = None;
        for home in [
            Home::<Program>::open_memory(config(&clock, project)).unwrap(),
            open_directory(),
        ] {
            let session = home.local_session(owner(), &clock).unwrap();
            let before = observe(&session, (1, 10, 0, Active), &[]);
            let report = session
                .schedule()
                .catch_up_until::<Recurrence>(
                    &home.desktop_clock::<Recurrence>().unwrap(),
                    WorthQueryClockCoordinate::from_nanoseconds(25),
                    WorthQueryTemporalCatchUpPolicy::bounded(4).unwrap(),
                )
                .unwrap();
            assert_eq!(
                (report.status(), report.fired(), report.failed()),
                (&OperationRefused, 0, 1)
            );
            let refusal = report.refusal().unwrap();
            assert_eq!(refusal.kind(), refusal_kind);
            let failure = refusal.invocation_failure().unwrap();
            assert_eq!(failure.kind(), invocation_kind);
            assert_eq!(failure.detail(), message);
            let domain = failure.domain_refusal().unwrap();
            assert_eq!((domain.code(), domain.message()), (code, message));
            drop(report);
            assert_eq!(observe(&session, (1, 10, 0, Active), &[]), before);
            original_commit = Some(before);
            drop(session);
            home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
        }
        let home = open_directory();
        let session = home.local_session(owner(), &clock).unwrap();
        assert_eq!(
            Some(observe(&session, (1, 10, 0, Active), &[])),
            original_commit
        );
        drop(session);
        home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
    }
}
