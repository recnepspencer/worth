//! The shared cooperative operation through both Store publication doors.
use std::panic::{catch_unwind, AssertUnwindSafe};

use worth_execution::{
    CancellationSource, ExecutionInterruptionView, ExecutionRequest, SerialMemoryBudget,
    SerialRequest,
};

use super::fixture::*;
use crate::physical_runtime::{
    AnchoredRecordOperationFailure, AnchoredRecordPublicationFailure,
    AnchoredRecordPublicationResume, AnchoredRecordPublicationStart, AnchoredRecordPublicationStep,
    AnchoredRecordStepCustodyPort, AnchoredRecordStepCustodyRefusal,
    AnchoredRecordStepRegistration, AnchoredRecordStepRetention, AnchoredRecordStoppedPoll,
    OrderedJournalOperationFailure, OrderedJournalPublication, OrderedJournalPublicationFailure,
    OrderedJournalPublicationResume, OrderedJournalPublicationStart, OrderedJournalStoppedPoll,
    PhysicalMutationIdempotencyIssuanceDenial, PhysicalMutationOutcome, ShutdownFenceDenial,
    ShutdownFlushPolicy,
};

fn interruption() -> ExecutionInterruptionView {
    let host = SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    );
    let (view, _) = ExecutionRequest::serial(&host)
        .run_native_with_checkpoint(|context| context.retain_interruption_view(None))
        .unwrap();
    view.unwrap()
}

fn entry() -> OrderedJournalPublication {
    OrderedJournalPublication::new(1, b"entry".to_vec(), placement(), deadline())
}

#[test]
fn a_returned_member_step_resumes_before_the_anchor_can_be_selected() {
    use AnchoredRecordPublicationStep as Step;

    let directory = tempfile::tempdir().unwrap();
    let serving = initialize(directory.path());
    let records = serving.anchored_records().unwrap();
    let AnchoredRecordPublicationStart::Ready {
        operation,
        recovery,
    } = records.start_publication(
        value(0, b"value", vec![inline_member(1, KIB)]),
        interruption(),
    )
    else {
        panic!("the record must admit");
    };
    let AnchoredRecordPublicationResume::Busy(recovery) = recovery.resume() else {
        panic!("a live endpoint cannot be lent again");
    };
    let Step::Pending(operation) = operation.drive(&records, None) else {
        panic!("the member append must first be submitted");
    };
    operation.wait();
    drop(operation);
    let AnchoredRecordPublicationResume::Ready(operation) = recovery.resume() else {
        panic!("recovery must reclaim the returned endpoint");
    };
    let Step::Ready(operation) = operation.drive(&records, None) else {
        panic!("settling the member must leave the anchor ready");
    };
    let observation = operation.observe();
    let [member] = observation.completed_prefix() else {
        panic!("there must be exactly one durably written member");
    };
    assert!(records.read(target(), 1 << 20).unwrap().is_none());
    let Step::Pending(operation) = operation.drive(&records, None) else {
        panic!("the anchor append must first be submitted");
    };
    operation.wait();
    let Step::Completed(selected) = operation.drive(&records, None) else {
        panic!("settling the anchor must issue a selected receipt");
    };
    assert_eq!(selected.members(), &[*member]);
    assert_eq!(
        records.read(target(), 1 << 20).unwrap().unwrap().members(),
        &[*member]
    );
}

#[test]
fn unwinding_returns_stopped_journal_custody_without_an_effect() {
    let directory = tempfile::tempdir().unwrap();
    let serving = initialize_with_journal(directory.path());
    let journal = serving.canonical_commits().unwrap();
    let quiet = serving.physical_mutation_observation();
    let OrderedJournalPublicationStart::Ready {
        operation,
        recovery,
    } = journal.start_publication(entry(), interruption())
    else {
        panic!("the tail successor must admit");
    };

    assert!(catch_unwind(AssertUnwindSafe(move || {
        let _operation = operation;
        panic!("caller unwound before submitting");
    }))
    .is_err());
    let OrderedJournalPublicationResume::Stopped {
        operation,
        recovery,
    } = recovery.resume()
    else {
        panic!("recovery must reclaim a stopped endpoint after unwinding");
    };
    let OrderedJournalStoppedPoll::Settled(observation) = operation.settle(&journal) else {
        panic!("an unsubmitted successor has nothing to settle");
    };
    assert!(observation.stopped());
    assert!(observation.mutation_identity().is_none());
    assert_eq!(serving.physical_mutation_observation(), quiet);

    let OrderedJournalPublicationResume::Stopped { operation, .. } = recovery.resume() else {
        panic!("stopped custody may be observed again");
    };
    assert!(matches!(
        operation.settle(&journal),
        OrderedJournalStoppedPoll::Settled(_)
    ));
    assert!(journal.publish(entry()).is_ok());
}

struct PanickingCustody;

impl AnchoredRecordStepCustodyPort for PanickingCustody {
    fn retain_step(
        &self,
        _: AnchoredRecordStepRegistration,
    ) -> Result<AnchoredRecordStepRetention, AnchoredRecordStepCustodyRefusal> {
        panic!("owner refused to retain the prepared step");
    }
}

#[test]
fn unwinding_during_retention_cancels_before_the_wal_effect() {
    let directory = tempfile::tempdir().unwrap();
    let serving = initialize(directory.path());
    let records = serving.anchored_records().unwrap();
    let AnchoredRecordPublicationStart::Ready {
        operation,
        recovery,
    } = records.start_publication(value(0, b"value", Vec::new()), interruption())
    else {
        panic!("the record must admit");
    };

    let AnchoredRecordPublicationStep::Failed(failure) =
        operation.step(&records, &PanickingCustody)
    else {
        panic!("retention panic must fail the publication");
    };
    assert!(matches!(
        failure.cause(),
        AnchoredRecordOperationFailure::Panicked
    ));
    let observation = failure.observe();
    assert!(matches!(
        observation.step_terminal().unwrap().outcome(),
        PhysicalMutationOutcome::ProvenNoEffect(_),
    ));
    let AnchoredRecordStoppedPoll::Failed(settled) = failure.into_stopped().settle(&records) else {
        panic!("settlement must retain physical cancellation evidence");
    };
    assert!(settled.observe().terminal().is_none());
    assert!(records.read(target(), 1 << 20).unwrap().is_none());
    // Both observers still exist. The stopped publication released the writer.
    assert!(records.publish(value(0, b"retry", Vec::new())).is_ok());
    assert!(recovery.observe().stopped());
}

#[test]
fn shutdown_refuses_both_publications_before_successor_planning() {
    let directory = tempfile::tempdir().unwrap();
    let serving = initialize_with_journal(directory.path());
    let records = serving.anchored_records().unwrap();
    let journal = serving.canonical_commits().unwrap();
    serving.begin_shutdown();

    use PhysicalMutationIdempotencyIssuanceDenial::Shutdown;
    assert!(matches!(
        journal.start_publication(entry(), interruption()),
        OrderedJournalPublicationStart::Refused(OrderedJournalOperationFailure::Publication(
            OrderedJournalPublicationFailure::Idempotency(Shutdown(
                ShutdownFenceDenial::ShuttingDown
            ))
        ))
    ));
    assert!(matches!(
        records.start_publication(value(0, b"value", Vec::new()), interruption()),
        AnchoredRecordPublicationStart::Refused(AnchoredRecordOperationFailure::Publication(
            AnchoredRecordPublicationFailure::Idempotency(Shutdown(
                ShutdownFenceDenial::ShuttingDown
            ))
        ))
    ));
    serving
        .finish_shutdown(ShutdownFlushPolicy::ImmediateFenceClose)
        .unwrap();
}
