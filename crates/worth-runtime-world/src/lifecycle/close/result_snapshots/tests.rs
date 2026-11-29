//! Real published results, original Native release cells and retained World progress.
use super::*;
use crate::branch::reference_test_fixture::{real_fixture, RealReferenceFixture};
use crate::facade::*;
use worth_execution::{CancellationSource, ExecutionRequest};

fn cursor(task: &RuntimeWorldResultSnapshotCleanup) -> &SnapshotCursor {
    let CooperativeRetirementState::Retiring(Some(cursor)) = &task.retirement else {
        panic!("cleanup has an active cursor");
    };
    cursor
}

type Owner = RuntimeWorldOwner<(), (), (), (), ()>;
fn published_delivery() -> (RealReferenceFixture, Owner, ConsumedCompositePublication) {
    let mut fixture = real_fixture(12, 12);
    let inputs = fixture.owner_inputs(
        RuntimeWorldBudgets::without_policy_limits(),
        RuntimeWorldClock::new(std::sync::Arc::new(
            worth_execution::time::TimeSampler::new(std::sync::Arc::new(
                worth_execution::time::ControlledTime::at_unix_secs(0),
            )),
        )),
    );
    let owner = RuntimeWorldOwner::builder()
        .with_execution_policy(inputs.execution.request_policy())
        .with_bridge_correspondence(inputs.bridge)
        .with_relational_services(inputs.relational)
        .with_signal_services(inputs.signal)
        .with_signal_definition_publication(inputs.signal_definition_publication)
        .with_budgets(inputs.budgets)
        .with_clock(inputs.clock)
        .build()
        .unwrap();
    let expected = match owner
        .lifecycle_port()
        .bootstrap_root(fixture.bootstrap_intent())
        .unwrap()
    {
        RuntimeWorldBootstrapOutcome::Performed(value) => value.product_branch().clone(),
        other => panic!("real bootstrap: {other:?}"),
    };
    let policy = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&policy);
    let cancel = RuntimeWorldCancellationSource::new();
    let prepared = owner
        .publication_port()
        .prepare_without_signal(
            expected,
            CompositePublicationIntent::without_signal(RelationalTransactionIntent::ordinary())
                .with_prepared_relational_candidate(
                    fixture.prepare_relational_owner_candidate(&request, "actual-result-cleanup"),
                ),
            &cancel.token(),
            None,
        )
        .unwrap();
    let performed =
        match owner
            .publication_port()
            .execute_without_signal(request, prepared, &cancel.token())
        {
            RuntimeWorldPublicationOutcome::Performed(value) => value,
            other => panic!("real publication: {other:?}"),
        };
    (fixture, owner, performed.consume())
}
fn published() -> (
    RealReferenceFixture,
    Owner,
    Arc<CommitResult>,
    CompositeOwnerExecutionResults,
) {
    let (fixture, owner, publication) = published_delivery();
    let facts = publication.component_results().evidence_image();
    let result = facts.retain_relational_commit_result().unwrap();
    drop(publication);
    let policy = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&policy);
    let report = owner.lifecycle_port().close(&request, &owner).unwrap();
    assert!(report.retained_records().is_empty());
    (fixture, owner, result, facts)
}
fn drive(
    task: &mut RuntimeWorldResultSnapshotCleanup,
    request: &ExecutionRequest<'_, '_>,
    native: &RelationalRuntime,
) -> RuntimeWorldResultSnapshotCleanupReport {
    loop {
        match task.advance(request, native).unwrap() {
            RuntimeWorldResultSnapshotCleanupProgress::Advanced => {}
            RuntimeWorldResultSnapshotCleanupProgress::Complete(report) => return report,
        }
    }
}
#[test]
fn result_cleanup_initialization_stop_and_current_refusals_keep_original_custody() {
    let (fixture, owner, result, facts) = published();
    let cancel = CancellationSource::new();
    let stopped = crate::test_execution_policy::serial_request().with_cancellation(cancel.token());
    cancel.cancel();
    assert!(matches!(
        owner.result_snapshot_cleanup_after_close(&ExecutionRequest::serial(&stopped)),
        Err(RuntimeWorldResultSnapshotCleanupDenial::Stopped(_))
    ));
    let policy = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&policy);
    let held = owner.root.state.close.lock().unwrap();
    assert!(matches!(
        owner.result_snapshot_cleanup_after_close(&request),
        Err(RuntimeWorldResultSnapshotCleanupDenial::Busy)
    ));
    drop(held);
    let mut task = owner.result_snapshot_cleanup_after_close(&request).unwrap();
    assert!(matches!(
        task.advance(&request, fixture.relational_runtime())
            .unwrap(),
        RuntimeWorldResultSnapshotCleanupProgress::Advanced
    ));
    assert!(
        cursor(&task).current.is_none(),
        "first exact root slot has no Native result"
    );
    task.advance(&request, fixture.relational_runtime())
        .unwrap();
    assert!(Arc::ptr_eq(
        &cursor(&task).current.as_ref().unwrap().original,
        &result
    ));
    let previous = cursor(&task).after.clone();
    assert!(matches!(
        task.advance(
            &ExecutionRequest::serial(&stopped),
            fixture.relational_runtime()
        ),
        Err(RuntimeWorldResultSnapshotCleanupDenial::Stopped(_))
    ));
    assert!(cursor(&task).current.as_ref().unwrap().observer.is_some());
    assert_eq!(cursor(&task).after, previous);
    let foreign = worth_relational::facade::runtime::RelationalRuntimeApi::builder()
        .build()
        .unwrap();
    assert!(matches!(
        task.advance(&request, &foreign),
        Err(RuntimeWorldResultSnapshotCleanupDenial::Native(
            NativeDenial::OwnerBindingMismatch
        ))
    ));
    assert!(cursor(&task).current.as_ref().unwrap().observer.is_some());
    assert_eq!(cursor(&task).after, previous);
    let report = drive(&mut task, &request, fixture.relational_runtime());
    assert_eq!((report.released(), report.already_released()), (1, 0));
    let report = drive(
        &mut task,
        &ExecutionRequest::serial(&stopped),
        fixture.relational_runtime(),
    );
    assert_eq!((report.released(), report.already_released()), (1, 0));
    let (identity, basis, _) = facts.settled_relational_parts().unwrap();
    let invalid =
        facts.with_relational_settled_receipt(identity, basis, result.outcome().commit.clone());
    assert!(
        invalid.result_for_snapshot_cleanup().is_err(),
        "receipt-only Published is not live snapshot absence"
    );
}

#[test]
fn result_cleanup_lost_observer_rejoins_same_cell_and_observes_complete_before_late_stop() {
    let (fixture, owner, result, _) = published();
    let policy = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&policy);
    let native = fixture.relational_runtime();
    let mut task = owner.result_snapshot_cleanup_after_close(&request).unwrap();
    task.advance(&request, native).unwrap();
    task.advance(&request, native).unwrap();
    // Actual removal is performed, but its returned observer is lost.
    let original = cursor(&task).current.as_ref().unwrap().original.clone();
    let observer = task
        .native
        .begin_commit_result_snapshot_cleanup(original.clone());
    assert!(matches!(
        observer.advance(&request, native),
        NativeProgress::Pending {
            cause: NativePending::Advanced,
            ..
        }
    ));
    assert!(cursor(&task).current.as_ref().unwrap().observer.is_none());
    assert!(Arc::ptr_eq(&original, &result));
    let mut observer = task.native.begin_commit_result_snapshot_cleanup(original);
    loop {
        match observer.advance(&request, native) {
            NativeProgress::Pending {
                task: same,
                cause: NativePending::Advanced,
            } => observer = same,
            NativeProgress::Complete { result: same, .. } => {
                assert!(Arc::ptr_eq(&same, &result));
                break;
            }
            other => panic!("actual same-cell retirement: {other:?}"),
        }
    }
    let cancel = CancellationSource::new();
    let stopped = crate::test_execution_policy::serial_request().with_cancellation(cancel.token());
    cancel.cancel();
    let report = match task
        .advance(&ExecutionRequest::serial(&stopped), native)
        .unwrap()
    {
        RuntimeWorldResultSnapshotCleanupProgress::Complete(report) => report,
        other => panic!("last captured result must terminalize without another check: {other:?}"),
    };
    assert_eq!((report.released(), report.already_released()), (0, 1));
    assert!(matches!(
        task.retirement,
        CooperativeRetirementState::Retired { .. }
    ));
    let repeated = drive(&mut task, &request, native);
    assert_eq!((repeated.released(), repeated.already_released()), (0, 1));
}

#[test]
fn prepaid_retirement_refuses_another_undelivered_publication_and_returns_both_original_owners() {
    let (_first_fixture, _first_owner, mut first) = published_delivery();
    let (second_fixture, _second_owner, second) = published_delivery();
    let identity = second.commit().identity().clone();
    let policy = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&policy);
    let first_history = first
        .take_history_protection()
        .expect("actual first history handoff");
    let prepaid = first.prepare_home_retirement(&request).unwrap();
    let (same_prepaid, mut same_second, cause) = match prepaid.begin(second) {
        Err(refusal) => refusal,
        Ok(_) => panic!("vacant storage cannot retire another pending handoff"),
    };
    assert!(matches!(
        cause,
        ConsumedPublicationRetirementDenial::UndeliveredCustody
    ));
    assert_eq!(same_second.commit().identity(), &identity);
    let second_history = same_second
        .take_history_protection()
        .expect("original history remains owed");
    let mut task = same_prepaid
        .begin(same_second)
        .unwrap_or_else(|_| panic!("actual handoff completed"));
    let cancel = worth_execution::CancellationSource::new();
    let stopped = crate::test_execution_policy::serial_request().with_cancellation(cancel.token());
    cancel.cancel();
    assert!(matches!(
        task.advance(
            &ExecutionRequest::serial(&stopped),
            second_fixture.relational_runtime()
        ),
        Err(ConsumedPublicationRetirementDenial::Execution(
            worth_execution::WorkCeilingDenial::Stopped(worth_execution::MapKernelStop::Cancelled)
        ))
    ));
    let mut task = task
        .into_retired()
        .err()
        .expect("stopped work cannot claim retirement");
    let mut complete = false;
    for _ in 0..32 {
        if task
            .advance(&request, second_fixture.relational_runtime())
            .unwrap()
            == ConsumedPublicationRetirementProgress::Complete
        {
            complete = true;
            break;
        }
    }
    assert!(
        complete,
        "the same original task resumes after cancellation"
    );
    task.into_retired()
        .unwrap_or_else(|_| panic!("World reported Complete"))
        .reclaim();
    drop((first_history, second_history));
}
