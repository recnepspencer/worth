use super::*;
use worth_query_host::facade::primary_graph::{BackpressurePosture, DeliveryCoalescing};

#[test]
fn live_keep_latest_reconciles_a_change_hidden_behind_an_unrelated_patch() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory_home(&clock);
    let me = owner(&home, &clock);
    let session = home.session(&me);
    let mut live = session
        .clone()
        .with_live_delivery(
            DeliveryCoalescing::KeepLatest,
            BackpressurePosture::OverflowMarker,
        )
        .subscribe(LiveReadyTasks {
            project: 1,
            priority: None,
            due_before: None,
        })
        .unwrap();
    assert_eq!(live.current().unwrap().len(), 2);

    session
        .run(SetTaskState {
            task: 3,
            state: "DONE".to_owned(),
        })
        .unwrap();
    session
        .run(RenameTask {
            task: 4,
            title: "irrelevant while done".to_owned(),
        })
        .unwrap();

    let rows = live
        .refresh(&session)
        .unwrap()
        .expect("a coalesced movement invalidates");
    assert_eq!(
        rows.iter().map(|row| row.task_key).collect::<Vec<_>>(),
        vec![1]
    );
    assert!(live.acknowledged_resume_basis().is_some());
    assert!(live.refresh(&session).unwrap().is_none());
    live.close().unwrap();
}
