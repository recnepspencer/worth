use worth_query_decl::facade::conditional::{IntervalAnchor, MissedTickPolicy};
use worth_query_host::facade::{
    domain::WorthQueryClockCoordinate,
    temporal_contribution::{WorthQueryTemporalCatchUpPolicy, WorthQueryTemporalCatchUpStatus},
};

use super::{
    adapters::{AuthControl, InvokerControls, ReminderFireLog},
    program::{mutate_reminder, open_directory_home_configured, read_reminders, unique_temp_dir},
    pump::catch_up,
    schema::MutateReminderInput,
    with_leased_request,
};

#[test]
fn missed_tick_policy_commits_the_native_successor_and_survives_reopen() {
    for (anchor, policy, fired, due) in [
        (
            IntervalAnchor::Registration,
            MissedTickPolicy::CatchUpAll,
            vec![10, 20, 30],
            40,
        ),
        (
            IntervalAnchor::ExplicitTick(4),
            MissedTickPolicy::SkipToLatest,
            vec![4, 34],
            44,
        ),
        (
            IntervalAnchor::Registration,
            MissedTickPolicy::CollapseToOne,
            vec![10],
            40,
        ),
    ] {
        let dir = unique_temp_dir("native-interval");
        let log = ReminderFireLog::default();
        let mut controls = InvokerControls::default();
        controls.missed_tick = Some(policy);
        controls.interval_anchor = Some(anchor);
        with_leased_request(512 * 1024 * 1024, None, |execution| {
            let open = || {
                open_directory_home_configured(
                    dir.clone(),
                    log.clone(),
                    AuthControl::valid(),
                    controls.clone(),
                    None,
                    execution,
                )
            };
            let home = open();
            mutate_reminder(
                &home,
                MutateReminderInput {
                    identity: "i1".into(),
                    revision: 1,
                    due: fired[0],
                    interval: 10,
                    max_fires: 10,
                    fired_count: 0,
                    lifecycle: "active".into(),
                },
                1,
            );
            let pump = |home: &super::program::ReminderHome, now, steps| {
                catch_up(
                    home,
                    WorthQueryClockCoordinate::from_nanoseconds(now),
                    execution,
                    WorthQueryTemporalCatchUpPolicy::bounded(steps).unwrap(),
                )
                .unwrap()
            };
            assert_eq!(pump(&home, 35, 1).fired(), 1);
            let next_due = fired.get(1).copied().unwrap_or(due);
            assert_eq!(read_reminders(&home)["i1"].due, next_due);
            home.close(execution).unwrap().reclaim();

            let home = open();
            assert_eq!(
                pump(&home, 35, 8).status(),
                &WorthQueryTemporalCatchUpStatus::CaughtUp
            );
            assert_eq!(
                log.snapshot()
                    .iter()
                    .map(|entry| entry.due)
                    .collect::<Vec<_>>(),
                fired
            );
            let row = &read_reminders(&home)["i1"];
            assert_eq!(row.due, due);
            assert_eq!(row.revision, 1 + fired.len() as u64);
            assert_eq!(pump(&home, due, 8).fired(), 1);
            home.close(execution).unwrap().reclaim();
        });
        std::fs::remove_dir_all(dir).unwrap();
    }
}
