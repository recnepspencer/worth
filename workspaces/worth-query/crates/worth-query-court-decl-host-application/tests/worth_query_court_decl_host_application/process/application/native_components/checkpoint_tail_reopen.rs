//! A Directory Home retains a long journal tail above its selected checkpoint.
use worth_execution::ExecutionRequest;
use worth_relational::facade::{history::BranchId, transactions::RecordRef};
use worth_store_application::ApplicationHomeCloseOutcome;

#[test]
fn directory_reopen_preserves_a_checkpoint_and_a_later_edited_journal_tail() {
    let directory = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let open = |initialize| {
        crate::durable_run::world::open(
            directory.path(),
            crate::schema_transition::SOURCE,
            initialize,
            &execution,
        )
        .unwrap()
    };
    let fixture = open(true);
    let home = &fixture.home;
    let runtime = home.relational().runtime();
    let branch = BranchId("main".into());
    let commit = |batch| {
        let committed = crate::workload::commit(runtime, &execution, &branch, batch).unwrap();
        runtime
            .snapshots()
            .release_snapshot(&committed.snapshot)
            .unwrap();
        committed
    };
    let seed = commit(crate::batches::create(0));
    let [RecordRef::Entity(edited)] = seed.changed_records.as_slice() else {
        panic!("the seed creates one entity");
    };
    for index in 1..53 {
        commit(crate::batches::create(index));
    }
    let checkpoint = home.checkpoint(&execution).unwrap();
    assert_eq!(checkpoint.covered().0, 53);
    commit(crate::batches::update(*edited, 53));
    for index in 54..101 {
        commit(crate::batches::create(index));
    }
    let expected = crate::workload::artifacts_of(&execution, runtime);
    assert_eq!(expected.len(), 101);
    let edited = [RecordRef::Entity(*edited)];
    let expected_state = crate::workload::states_of(runtime, &edited);
    // Lose the serving owner without checkpointing the edit. This reopen
    // must exercise journal replay above the selected prefix.
    drop(fixture);

    let reopened = open(false);
    let assert_recovered = |runtime: &worth_relational::facade::runtime::RelationalRuntime| {
        assert_eq!(crate::workload::artifacts_of(&execution, runtime), expected);
        assert_eq!(crate::workload::states_of(runtime, &edited), expected_state);
    };
    assert_recovered(reopened.home.relational().runtime());
    let closed = reopened
        .home
        .close(&execution)
        .unwrap_or_else(|refusal| panic!("close after journal recovery: {:?}", refusal.reason()));
    assert!(matches!(
        closed,
        ApplicationHomeCloseOutcome::Closed {
            checkpoint: Ok(_),
            ..
        }
    ));
    drop(closed);
    let reopened = open(false);
    assert_recovered(reopened.home.relational().runtime());
    crate::durable_run::world::close(reopened, &execution);
}
