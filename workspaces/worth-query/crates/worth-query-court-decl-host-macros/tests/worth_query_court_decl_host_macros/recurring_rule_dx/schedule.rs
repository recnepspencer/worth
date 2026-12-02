//! Runtime schedule actions use the same rule rows and clock as startup seeds.
use super::*;
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{application_schema::UnitApplicationValueBinding, WorthQueryAction};
use worth_query_host::facade::{
    temporal_contribution::WorthQueryRecurringScheduleDecision, WorthQueryHostSession,
};

fn hub_scope(_: &ScheduleRecurrence) -> String {
    "hub".into()
}

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = Schema, context = Desktop, namespace = NAMESPACE,
    input = ScheduleRecurrenceInput, operation = ScheduleRecurrenceOp,
    binding = ScheduleRecurrenceBinding, delivery = RecurrenceScheduled,
    result = UnitApplicationValueBinding, decision = WorthQueryRecurringScheduleDecision<Schema, Rule>,
    scope = RuleRecord::COL.rule_id, scope_value = hub_scope, program, principal_only,
    access(
        read_entities: [Rule];
        read_fields: [RuleRecord::COL.rule_id, RuleRecord::COL.revision, RuleRecord::COL.due_ns,
            RuleRecord::COL.interval_ns, RuleRecord::COL.max_fires, RuleRecord::COL.lifecycle,
            RuleRecord::COL.gate];
        writes: [RuleRecord::COL.rule_id, RuleRecord::COL.fired_count, RuleRecord::COL.revision, RuleRecord::COL.due_ns, RuleRecord::COL.interval_ns,
            RuleRecord::COL.max_fires, RuleRecord::COL.lifecycle, RuleRecord::COL.gate];
        creates: [Rule];
        links: [HubRules];
    )
)]
pub(super) struct ScheduleRecurrence {
    pub(super) rule_id: String,
    pub(super) due_ns: u64,
    pub(super) interval_ns: u64,
    pub(super) max_fires: u64,
    pub(super) lifecycle: WorthQueryRecurringLifecycle,
}

type Session<'home> = WorthQueryHostSession<'home, Schema, Program>;

fn rules(session: &Session<'_>) -> Vec<RuleView> {
    session.query(ReadRules { hub: "hub".into() }).unwrap()
}

fn catch_up(session: &Session<'_>, now: u64) -> usize {
    session
        .schedule()
        .catch_up_until::<Recurrence>(
            WorthQueryClockCoordinate::from_nanoseconds(now),
            WorthQueryTemporalCatchUpPolicy::bounded(4).unwrap(),
        )
        .unwrap()
        .fired()
}

#[test]
fn runtime_schedule_creates_fires_and_reschedules_a_rule_on_both_media() {
    use WorthQueryRecurringLifecycle::{Active, Cancelled};
    let clock = WorthQueryAdmissionClock::system();
    let directory = TestDirectory::new("recurring-runtime-schedule");
    for path in [None, Some(directory.path())] {
        let open = || match path {
            Some(path) => Home::<Program>::open_directory(path, config(&clock, false)).unwrap(),
            None => Home::<Program>::open_memory(config(&clock, false)).unwrap(),
        };
        let mut home = open();
        let expected = RuleView {
            rule_id: "standup".into(),
            revision: 3,
            due_ns: 40,
            interval_ns: 15,
            max_fires: 5,
            fired_count: 1,
            lifecycle: Cancelled,
        };
        {
            let session = home.local_session(owner(), &clock).unwrap();
            assert!(rules(&session).is_empty());

            let action = ScheduleRecurrence {
                rule_id: "standup".into(),
                due_ns: 10,
                interval_ns: 10,
                max_fires: 4,
                lifecycle: Active,
            };
            let before = session.snapshot().unwrap().selected_commit().ordinal();
            let Err(refusal) = session.run(ScheduleRecurrence {
                rule_id: "hub".into(),
                ..action.clone()
            }) else {
                panic!("the schedule action accepted the hub identifier");
            };
            assert!(
                format!("{refusal:?}").contains("HubRuleIdentifier"),
                "{refusal:?}"
            );
            assert_eq!(
                session.snapshot().unwrap().selected_commit().ordinal(),
                before
            );

            session
                .run(action)
                .expect("create the rule after opening the Home");
            let initial = RuleView {
                revision: 1,
                due_ns: 10,
                interval_ns: 10,
                max_fires: 4,
                fired_count: 0,
                lifecycle: Active,
                ..expected.clone()
            };
            assert_eq!(rules(&session), [initial.clone()]);
            assert_eq!(catch_up(&session, 10), 1);
            assert_eq!(
                rules(&session),
                [RuleView {
                    revision: 2,
                    due_ns: 20,
                    fired_count: 1,
                    ..initial
                }]
            );
            session
                .run(ScheduleRecurrence {
                    rule_id: expected.rule_id.clone(),
                    due_ns: 40,
                    interval_ns: 15,
                    max_fires: 5,
                    lifecycle: Cancelled,
                })
                .expect("reschedule and cancel the existing rule");
            assert_eq!(rules(&session), [expected.clone()]);
        }
        if path.is_some() {
            home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
            home = open();
        }
        let session = home.local_session(owner(), &clock).unwrap();
        assert_eq!(catch_up(&session, 70), 0);
        assert_eq!(rules(&session), [expected]);
        drop(session);
        home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
    }
}
