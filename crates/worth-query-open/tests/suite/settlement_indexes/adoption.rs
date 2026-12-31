use super::*;
use worth_query_ops::{OpsDraftAdvancedExt, OpsSessionExt};

#[test]
fn adopting_ranked_emissions_wakes_history_once_without_running_any_stage() {
    let disk = RamDisk::new();
    let runs = Calls::default();
    let open = || {
        timetable(
            &disk,
            1,
            Calls::default(),
            Calls::default(),
            false,
            runs.clone(),
        )
    };
    let take = || std::mem::take(&mut *runs.lock().unwrap());
    let home = open();
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let (left, _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            d.insert(marker(track, 20, 0.1))?;
            d.insert(booking(track, 7, 8, 15, 0.1))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(answer(&s), [7, 0, 7]);
    // Count every user producer, including speculative calls.
    let mut phases = vec![take()];
    let mut stream = s.changes().unwrap();
    let before = s.branch_head().unwrap();
    let gesture = s.begin_gesture().unwrap();
    for start in [9, 11] {
        gesture
            .act(Run::fresh(who, Edit {}), |d, _| {
                d.set(left, Booking::START, start)
            })
            .and_then(Acted::executed)
            .unwrap();
        phases.push(take());
    }
    let stats = worth_query_ops::OpsHome::new(&home).diagnostics();
    let executions = || {
        [
            stats
                .settlement_stats::<Assign>(None)
                .unwrap()
                .settlement
                .executions,
            stats
                .settlement_stats::<Check>(None)
                .unwrap()
                .settlement
                .executions,
            stats
                .settlement_stats::<Resolve>(None)
                .unwrap()
                .settlement
                .executions,
            stats
                .settlement_stats::<Total>(None)
                .unwrap()
                .settlement
                .executions,
            stats
                .settlement_stats::<Early>(None)
                .unwrap()
                .settlement
                .executions,
        ]
    };
    let before_adoption = executions();
    let receipt = gesture.adopt(Some("Move booking")).unwrap();
    assert_eq!(executions(), before_adoption);
    phases.push(take());
    assert_eq!(answer(&s), [0, 7]);
    assert!(matches!(
        stream.poll().unwrap(),
        worth_query_host::Frame::Delta(_)
    ));
    assert_eq!(stream.poll().unwrap(), worth_query_host::Frame::Quiet);
    let log = s.commit_log(None, 1).unwrap();
    assert_eq!(Some(log.records()[0].commit()), receipt.commit());
    assert_eq!(log.records()[0].summary(), "Move booking");
    assert!(s.history().undo(&before).is_err());
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(answer(&s), [7, 0, 7]);
    s.history().redo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(answer(&s), [0, 7]);
    phases.push(take());
    drop(stream);
    drop(s);
    drop(home);
    let home = open();
    assert_eq!(answer(&home.session(who).unwrap()), [0, 7]);
    phases.push(take());
    assert_eq!(
        phases.iter().map(Vec::len).collect::<Vec<_>>(),
        // Base, two drags, adoption, undo/redo and cold reopen.
        [8, 2, 3, 0, 0, 0],
        "{phases:?}"
    );
}

#[test]
fn draft_settlement_stop_survives_a_second_limit_and_releases_the_unique_key() {
    use std::num::NonZeroU64;
    use worth_query_host::ExecutionBudget;
    use worth_query_ops::CancellationSource;
    let home = open(&RamDisk::new(), 2, Calls::default());
    let who = principal(&home, "editor", EDITOR);
    let session = home.session(who).unwrap();
    let source = CancellationSource::new();
    let budget = ExecutionBudget::bounded(NonZeroU64::MAX, NonZeroU64::MAX);
    let write = |stop: &CancellationSource| {
        session
            .act(Run::fresh(who, Edit {}), |draft, _| {
                draft.limit_settlement(budget, stop.token());
                draft.limit_settlement(budget, CancellationSource::new().token());
                draft.insert(Track {
                    calendar: 1,
                    support: 1,
                })
            })
            .and_then(Acted::executed)
    };
    source.cancel();
    assert_eq!(
        write(&source).err().unwrap().interruption(),
        Some(worth_query_host::Interruption::Cancelled)
    );
    write(&CancellationSource::new()).unwrap();
}
