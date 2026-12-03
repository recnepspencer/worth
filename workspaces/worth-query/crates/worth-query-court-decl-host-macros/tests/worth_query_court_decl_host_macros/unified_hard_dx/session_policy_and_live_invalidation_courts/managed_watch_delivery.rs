use super::*;
use std::sync::Arc;
use worth_query_host::facade::primary_graph::{
    BackpressurePosture, BridgeLiveSubscriptionWake, DeliveryCoalescing,
};

#[test]
fn managed_watch_coalesces_to_the_latest_matching_commit_and_acknowledges_it() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory_home(&clock);
    let wake = Arc::new(BridgeLiveSubscriptionWake::default());
    let session = home
        .session(owner(&home, &clock))
        .with_live_delivery(
            DeliveryCoalescing::KeepLatest,
            BackpressurePosture::OverflowMarker,
        )
        .with_live_wake(wake.clone());
    let intent = FindTasksByTitle {
        project: 1,
        prefix: "Review".into(),
    };
    session.ensure_index_ready(intent.clone()).unwrap();
    let mut watch = session.live().watch(intent).unwrap();
    let initial_basis = watch.acknowledged_resume_basis();

    for state in ["REVIEW", "DONE"] {
        let generation = wake.generation();
        session
            .run(SetTaskState {
                task: 3,
                state: state.into(),
            })
            .unwrap();
        assert!(
            wake.generation() > generation,
            "the commit already notified Bridge"
        );
    }
    let relevant_commit = session.pin_snapshot().unwrap().selected_commit().clone();
    session
        .run(SetTaskState {
            task: 1,
            state: "DONE".into(),
        })
        .unwrap();

    let rows = watch.refresh(&session).unwrap().unwrap();
    assert_eq!(rows[0].state, "DONE");
    assert_eq!(
        watch.last_notification().unwrap().composite_commit(),
        &relevant_commit
    );
    let acknowledged = watch.acknowledged_resume_basis().unwrap();
    assert_ne!(Some(acknowledged), initial_basis);
    assert!(watch.refresh(&session).unwrap().is_none());
    watch.close().unwrap();
}

#[test]
fn bounded_live_fanout_keeps_fast_subscribers_current_after_slow_overflow() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory_home(&clock);
    let session = home.session(owner(&home, &clock)).with_live_delivery(
        DeliveryCoalescing::BoundedBatch(2),
        BackpressurePosture::OverflowMarker,
    );
    let intent = LiveReadyTasks {
        project: 1,
        priority: None,
        due_before: None,
    };
    let mut slow = session.subscribe(intent.clone()).unwrap();
    let mut fast = [
        session.subscribe(intent.clone()).unwrap(),
        session.subscribe(intent).unwrap(),
    ];
    assert_eq!(home.primary_graph().live_window_count_for_test(), 1);
    for state in ["DONE", "OPEN", "DONE", "OPEN"] {
        session
            .run(SetTaskState {
                task: 3,
                state: state.into(),
            })
            .unwrap();
        for watch in &mut fast {
            let rows = watch.refresh(&session).unwrap().unwrap();
            assert_eq!(rows.iter().any(|row| row.task_key == 3), state == "OPEN");
        }
    }
    assert!(matches!(
        slow.refresh(&session),
        Err(WorthQueryTypedLiveRefreshDenial::Overflow(_))
    ));
    assert!(slow.current().is_none());
    drop(slow);
    assert_eq!(home.primary_graph().live_window_count_for_test(), 1);
    drop(fast);
    assert_eq!(home.primary_graph().live_window_count_for_test(), 0);
}

#[test]
fn revoked_managed_watch_withholds_a_pending_delivery_and_retires() {
    use super::super::{
        actions::{watcher_identity, DisableMapping},
        program::{HostAudience, LocalProcessMethod},
        schema::DaymarkPrincipal,
    };
    use worth_query_decl::facade::authentication::WorthQueryPrincipalMappingStatus;
    use worth_query_host::facade::{
        admission::authenticated_principal::WorthQueryLocalProcessPrincipal,
        primary_graph::WorthQueryApplicationPrincipalKey,
    };

    let clock = WorthQueryAdmissionClock::system();
    let identity = watcher_identity();
    let build = ApplicationBuildIdentity::parse("5a5a5a5a-5a5a-5a5a-5a5a-5a5a5a5a5a5a").unwrap();
    let home: DaymarkHome = WorthQueryApplicationHome::open_memory(
        WorthQueryHomeConfig::new(build, (DaymarkRuntime::new(),))
            .with_clock(clock.clone())
            .with_initial_state(|_, graph, installed| {
                seed(graph, installed)?;
                graph.bind_principal(
                    &installed
                        .principal_binding(DaymarkPrincipal::reference())
                        .unwrap(),
                    WorthQueryApplicationPrincipalKey::new("daymark-watcher").unwrap(),
                    2_u64,
                    identity.clone(),
                    WorthQueryPrincipalMappingStatus::Enabled,
                )?;
                Ok(())
            }),
    )
    .unwrap();
    let watcher = WorthQueryLocalProcessPrincipal::new(
        identity.clone(),
        HostAudience,
        LocalProcessMethod,
        Duration::from_secs(60),
    )
    .unwrap();
    let wake = Arc::new(BridgeLiveSubscriptionWake::default());
    let session = home
        .local_session(watcher, &clock)
        .unwrap()
        .with_live_wake(wake.clone());
    let admin = home.session(owner(&home, &clock));
    let intent = FindTasksByTitle {
        project: 1,
        prefix: "Review".into(),
    };
    admin.ensure_index_ready(intent.clone()).unwrap();
    let mut watch = session.live().watch(intent).unwrap();
    admin
        .run(SetTaskState {
            task: 3,
            state: "REVIEW".into(),
        })
        .unwrap();
    admin.run(DisableMapping {}).unwrap();
    assert!(matches!(
        watch.refresh(&session),
        Err(WorthQueryTypedManagedIndexRefreshDenial::Query(
            WorthQueryApplicationRequestQueryDenial::PrincipalResolution(_)
        ))
    ));
    assert!(watch.current().is_none());
    let retired = wake.generation();
    admin
        .run(SetTaskState {
            task: 3,
            state: "DONE".into(),
        })
        .unwrap();
    assert_eq!(
        wake.generation(),
        retired,
        "the revoked cursor no longer receives wakes"
    );
    watch.close().unwrap();
}
