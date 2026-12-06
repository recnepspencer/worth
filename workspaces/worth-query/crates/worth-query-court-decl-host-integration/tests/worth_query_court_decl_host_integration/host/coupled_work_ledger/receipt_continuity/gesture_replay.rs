use super::*;
use worth_query_host::facade::WorkspaceGestureAdoption;

const REPLAY_LABEL: &str = "Retry value change";

#[test]
fn a_gesture_replays_a_serving_batch_and_cancels_without_moving_the_head() {
    with_media("gesture-serving-batch-retry", |path| {
        let clock = WorthQueryAdmissionClock::system();
        let home = open(path, &clock);
        let session = home.local_session(local_principal(), &clock).unwrap();
        let original = commit_serving_batch(&session);
        let serving = session.undo().cursor().unwrap();
        let health = home.diagnostics().storage_health().unwrap();
        let owner = session.clone().into_owned();
        let gesture = owner.begin_gesture(REPLAY_LABEL).unwrap();
        let fork = gesture.with_session(|session| session.branch().occurrence_ordinal());
        let tap = home
            .diagnostics()
            .subscribe_transactions(TransactionTapConfig::bounded(4).unwrap(), || {})
            .unwrap();

        gesture.with_session(|session| {
            let before = head(session);
            assert_replayed_output(session, 1, 11, &original);
            let (changed, work) = session
                .with_work_ledger()
                .record(|session| publish(session.batch(), 1, (SHARED, Some(12)), Some(101)));
            assert!(
                matches!(changed, Outcome::IdempotencyIntentDrift),
                "{changed:?}"
            );
            assert_eq!(work.producer_evals::<Producer>(), 0);
            assert_eq!(head(session), before);
        });
        gesture
            .cancel()
            .unwrap_or_else(|(_, cause)| panic!("{cause:?}"));

        assert_eq!(session.undo().cursor().unwrap(), serving);
        assert!(owner.workspace().unsettled_gestures().unwrap().is_empty());
        assert!(home
            .branches()
            .installed_product_branches(&session)
            .unwrap()
            .branches()
            .iter()
            .all(|branch| branch.lifecycle_incarnation().ordinal() != fork));
        assert_eq!(
            home.diagnostics()
                .storage_health()
                .unwrap()
                .active_frontier_pins,
            health.active_frontier_pins
        );
        assert!(tap.drain_since(0).events.is_empty());
        drop((tap, owner, session, original));
        close(home);
    });
}

#[test]
fn a_gesture_replays_adopted_batches_after_reopen_without_adding_an_undo_step() {
    with_media("gesture-adopted-batch-retry", |path| {
        let clock = WorthQueryAdmissionClock::system();
        let home = open(path, &clock);
        let root = commit_serving_batch(&home.local_session(local_principal(), &clock).unwrap());
        let (_, first) = commit_and_adopt(&home, &clock, 2, 12);
        let (_, second) = commit_and_adopt(&home, &clock, 3, 13);
        let home = reopen(home, path, &clock);
        let owner = home
            .local_session(local_principal(), &clock)
            .unwrap()
            .into_owned();
        let before = owner.undo().cursor().unwrap();
        let gesture = owner.begin_gesture(REPLAY_LABEL).unwrap();
        let tap = home
            .diagnostics()
            .subscribe_transactions(TransactionTapConfig::bounded(4).unwrap(), || {})
            .unwrap();
        gesture.with_session(|session| {
            let fork_head = head(session);
            assert_replayed_output(session, 1, 11, &root);
            assert_replayed_output(session, 2, 12, &first);
            assert_replayed_output(session, 3, 13, &second);
            assert_eq!(head(session), fork_head);
            assert_eq!(outputs(session), [13, 101]);
        });
        let WorkspaceGestureAdoption::Unchanged {
            receipt,
            snapshot: Some(snapshot),
            pending_cleanup: None,
        } = gesture
            .adopt_and_pin()
            .unwrap_or_else(|(_, cause)| panic!("{cause:?}"))
        else {
            panic!("the unchanged fork retires and the serving revision pins");
        };
        assert_eq!(receipt.branch, home.active_branch());
        assert_eq!(&receipt.commit, before.head.selected_commit());
        assert_eq!(snapshot.selected_commit(), &receipt.commit);
        assert_eq!(
            snapshot.query(ReadOutput { owner: INHERITING }).unwrap()[0].value,
            13
        );
        let after = owner.undo().cursor().unwrap();
        assert_eq!(after, before);
        assert!(tap.drain_since(0).events.is_empty());
        let undone = owner.undo().undo(after.head).unwrap();
        assert_eq!(
            RecordedCommitIdentity::from(*undone.current_head.selected_commit()),
            first.new_product_head().selected_commit()
        );
        assert!(owner.workspace().unsettled_gestures().unwrap().is_empty());
        drop((snapshot, tap, owner));
        close(home);
    });
}

fn commit_serving_batch(session: &Session<'_, Program>) -> Original {
    let outcome = publish(session.batch(), 1, (SHARED, Some(11)), Some(101));
    let Outcome::Committed(committed) = outcome else {
        panic!("the serving batch must commit: {outcome:?}");
    };
    let original = recovered_batch(publish(session.batch(), 1, (SHARED, Some(11)), Some(101)));
    assert_original_receipt(&original, committed.receipt());
    original
}

fn assert_replayed_output(
    session: &Session<'_, Program>,
    key: u64,
    value: u64,
    original: &Original,
) {
    let (replayed, work) = session.with_work_ledger().record(|session| {
        let replayed = recovered_batch(publish(
            session.batch(),
            key,
            (SHARED, Some(value)),
            Some(101),
        ));
        let snapshot = session
            .snapshot_at_original_receipt(&replayed, NonZeroUsize::new(16).unwrap())
            .unwrap();
        assert_eq!(
            RecordedCommitIdentity::from(*snapshot.selected_commit()),
            original.new_product_head().selected_commit()
        );
        for (owner, expected) in [(INHERITING, value), (OVERRIDING, 101)] {
            let rows = snapshot.query(ReadOutput { owner }).unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].value, expected);
        }
        replayed
    });
    assert_eq!(&replayed, original);
    assert_eq!(work.producer_evals::<Producer>(), 0);
}

#[test]
fn a_replay_only_gesture_refuses_adoption_after_its_parent_advances() {
    with_media("stale-replay-only-gesture", |path| {
        let clock = WorthQueryAdmissionClock::system();
        let home = open(path, &clock);
        let parent = home.local_session(local_principal(), &clock).unwrap();
        let original = commit_serving_batch(&parent);
        let owner = parent.clone().into_owned();
        let gesture = owner.begin_gesture(REPLAY_LABEL).unwrap();
        let fork_head = gesture.with_session(|fork| {
            let before = head(fork);
            assert_replayed_output(fork, 1, 11, &original);
            assert_eq!(head(fork), before);
            before
        });

        let outcome = publish(parent.batch(), 2, (SHARED, Some(12)), Some(102));
        assert!(matches!(outcome, Outcome::Committed(_)), "{outcome:?}");
        drop(outcome);
        let serving = parent.undo().cursor().unwrap();
        let Err((
            gesture,
            worth_query_host::facade::WorkspaceGestureAdoptDenial::ParentBranchAdvanced {
                actual: Some(actual),
            },
        )) = gesture.adopt_and_pin()
        else {
            panic!("the replay-only fork must return custody when its parent advances");
        };
        assert_eq!(actual.branch, parent.branch());
        assert_eq!(&actual.commit, serving.head.selected_commit());
        assert_eq!(gesture.with_session(head), fork_head);
        assert_eq!(gesture.with_session(outputs), [11, 101]);
        assert_eq!(parent.undo().cursor().unwrap(), serving);
        assert_eq!(outputs(&parent), [12, 102]);
        gesture
            .cancel()
            .unwrap_or_else(|(_, cause)| panic!("{cause:?}"));
        assert!(owner.workspace().unsettled_gestures().unwrap().is_empty());

        drop((parent, owner));
        close(home);
    });
}
