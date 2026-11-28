use std::num::NonZeroUsize;
use std::time::Duration;

use worth_relational::facade::publication::{
    CommitTouchEntities, CommitTouchInterest, CommitTouchWindow,
};

use crate::domain_computation::primary_graph::tests::inbound_admission::fixture::installed_world;
use crate::domain_computation::primary_graph::tests::inbound_admission::verifier::signed_envelope;
use crate::domain_computation::primary_graph::tests::inbound_admission::verifier::signed_envelope_for_seconds;
use worth_query_execution::facade::domain_computation::WorthQueryInboundReceiptPosture;

#[test]
fn performed_completion_reaches_the_canonical_subscription_once_and_terminal_turns_over() {
    let world = installed_world();
    let dispatch = { world.commit_dispatch(51, "route-observed-notice") };
    let outbox = dispatch.dispatch_outbox().unwrap();
    let graph =
        (*(*world.application.runtime_for_test()).primary_provider_for_test()).graph_for_test();
    let serial = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(None),
        worth_execution::CancellationSource::new().token(),
        None,
    );
    let execution = worth_execution::ExecutionRequest::serial(&serial);
    let latest = || {
        graph.with_runtime_for_test(&execution, |runtime| {
            runtime.publication().commit_touches().latest_position()
        })
    };
    let branch = &dispatch.commit_reference().branch_id;
    let before = latest();
    let envelope = signed_envelope_for_seconds(outbox, [0xb1; 32], outbox.payload(), false, 1);
    let request = worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope();
    assert_eq!(
        world
            .application
            .receive_inbound_occurrence(&world.verifier, &envelope, &request)
            .unwrap()
            .posture(),
        WorthQueryInboundReceiptPosture::Performed,
    );
    let after = latest();
    let batch = graph.with_runtime_for_test(&execution, |runtime| {
        runtime
            .publication()
            .commit_touches()
            .touched_commits_after(
                &execution,
                CommitTouchWindow {
                    branch: Some(branch),
                    after: before,
                    through: after,
                    maximum_commits: 2,
                    interest: CommitTouchInterest::EveryCommit(CommitTouchEntities::Slice(&[])),
                },
            )
            .unwrap()
    });
    assert_eq!(batch.commits().len(), 1);
    assert_ne!(
        batch.commits()[0].commit,
        dispatch.commit_reference().commit_id
    );
    assert_eq!(batch.next_cursor, after);
    assert!(batch.caught_up_to_latest);

    let replay = world
        .application
        .receive_inbound_occurrence(&world.verifier, &envelope, &request)
        .unwrap();
    assert!(matches!(
        replay.posture(),
        WorthQueryInboundReceiptPosture::Performed
            | WorthQueryInboundReceiptPosture::AlreadyAccepted
            | WorthQueryInboundReceiptPosture::AlreadyCompleted
    ));
    assert_eq!(
        latest(),
        after,
        "retry must not publish the completion twice",
    );

    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(
        world
            .application
            .cleanup_completed_inbound_occurrences(&world.verifier, NonZeroUsize::new(1).unwrap(),)
            .unwrap()
            .reclaimed(),
        1,
        "delivered terminal no longer pins the accepted slot",
    );
    let next = { world.commit_dispatch(52, "after-route-turnover") };
    let next_outbox = next.dispatch_outbox().unwrap();
    assert_eq!(
        world
            .application
            .receive_inbound_occurrence(
                &world.verifier,
                &signed_envelope(next_outbox, [0xb2; 32], next_outbox.payload(), false),
                &request,
            )
            .unwrap()
            .posture(),
        WorthQueryInboundReceiptPosture::Performed,
    );
}
