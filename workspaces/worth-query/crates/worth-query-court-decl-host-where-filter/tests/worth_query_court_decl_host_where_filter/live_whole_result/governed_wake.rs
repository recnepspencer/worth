use std::sync::Arc;

use worth_query_host::facade::{
    application_entry::WorthQueryApplicationRequestExt,
    primary_graph::{
        BridgeLiveSubscriptionWake, ObservationPolicy, WorthQueryApplicationWholeResultLiveOutcome,
    },
    WorthQueryApplicationHomeLocation,
};
use worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::{
    authenticate_operator, request_scope,
};

use super::{
    access::{InspectBoard, ReadBoard, ReadBoardAccess},
    mutate_op,
    queries::GovTodayIntent,
    seed,
    world::{
        close_directory_home, live_limits, open_inspection_home, run_mutate, TODAY_CUTOFF_DAYS,
    },
};

#[test]
fn governed_whole_result_wake_in_memory() {
    governed_wake(WorthQueryApplicationHomeLocation::MemoryOnly);
}

#[test]
fn governed_whole_result_wake_in_directory() {
    let directory =
        std::env::temp_dir().join(format!("worth-governed-wake-{}", std::process::id()));
    governed_wake(WorthQueryApplicationHomeLocation::Directory(
        directory.clone(),
    ));
    std::fs::remove_dir_all(directory).unwrap();
}

fn governed_wake(location: WorthQueryApplicationHomeLocation) {
    use WorthQueryApplicationWholeResultLiveOutcome::{
        AuthorizationDenied, Closed, Delivered, Pending, StalePrincipal,
    };

    let home = open_inspection_home(
        location,
        &[
            seed(1, "p1", "open", Some(TODAY_CUTOFF_DAYS)),
            seed(2, "p2", "open", Some(TODAY_CUTOFF_DAYS)),
        ],
        &[],
    );
    let host = home.runtime();
    let scope = request_scope();
    let principal = authenticate_operator(host.installed_schema(), &scope);
    let request = host.runtime().request(&principal, &scope);
    let wake = Arc::new(BridgeLiveSubscriptionWake::default());
    let subscribe = || {
        request
            .query(GovTodayIntent {
                project: "p1".into(),
                cutoff_days: TODAY_CUTOFF_DAYS,
            })
            .subscribe_whole_result_governed(
                ReadBoard::reference(),
                InspectBoard::reference(),
                ReadBoardAccess {
                    project: "p1".into(),
                },
                live_limits()
                    .with_observation(ObservationPolicy::meaningful_change())
                    .with_wake(Arc::clone(&wake)),
            )
            .map_err(Box::new)
    };

    let mut subscription = subscribe().expect("governed subscription opens");
    let rows = subscription.initial().unwrap().rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].key, 1);
    let idle = wake.generation();
    run_mutate(host, mutate_op("p1", 5, 1, 0, 0, "unobserved notes"), 1);
    let after_notes = wake.generation();
    run_mutate(host, mutate_op("p2", 4, 2, 0, 0, "other project title"), 2);
    let after_other_project = wake.generation();
    run_mutate(host, mutate_op("p2", 6, 0, 2, 0, "grant-p2"), 7);
    let after_other_scope_grant = wake.generation();
    assert!(matches!(subscription.next(&request).unwrap(), Pending));

    run_mutate(host, mutate_op("p1", 4, 1, 0, 0, "new title"), 3);
    assert_eq!(wake.generation(), after_other_scope_grant + 1);
    let Delivered(update) = subscription.next(&request).unwrap() else {
        panic!("the watched field edit must deliver");
    };
    assert_eq!(update.snapshot().rows()[0].title, "new title");
    drop(update);

    let before_revocation = wake.generation();
    run_mutate(host, mutate_op("p1", 6, 0, 2, 0, "grant-p1"), 4);
    assert_eq!(wake.generation(), before_revocation + 1);
    assert!(matches!(
        subscription.next(&request).unwrap(),
        AuthorizationDenied(_)
    ));
    assert!(matches!(subscription.next(&request).unwrap(), Closed));
    assert!(subscribe().is_err());
    drop(subscription);

    run_mutate(host, mutate_op("p1", 6, 0, 1, 0, "grant-p1"), 5);
    let mut restored = subscribe().expect("restoring the grant allows a fresh subscription");
    assert_eq!(restored.initial().unwrap().rows()[0].title, "new title");
    let before_disable = wake.generation();
    run_mutate(host, mutate_op("p1", 7, 0, 0, 0, ""), 6);
    assert_eq!(wake.generation(), before_disable + 1);
    assert!(matches!(restored.next(&request).unwrap(), StalePrincipal));
    drop(restored);

    close_directory_home(home);
    assert_eq!(
        [after_notes, after_other_project, after_other_scope_grant],
        [idle; 3]
    );
}
