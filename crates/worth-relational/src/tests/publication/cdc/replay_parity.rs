use crate::tests::support::*;

#[test]
fn memory_subscriber_stream_keeps_patch_parity_when_later_retained_envelope_is_missing() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = runtime_with_test_schema();
    let _first = create_entity_outcome(execution, &runtime, "a");
    runtime
        .durability_authority()
        .checkpoint(execution)
        .unwrap();
    let second = create_entity_outcome(execution, &runtime, "b");
    let _third = create_entity_outcome(execution, &runtime, "c");

    assert!(runtime
        .history_authority()
        .evict_commit_envelope_preserving_patch_position_for_durable_recovery_test(
            second.commit.commit_id,
        ));

    let patch_batch = runtime
        .publication()
        .read_patch_stream(
            execution,
            PatchStreamRequest {
                after_position: None,
                max_commits: 8,
            },
        )
        .unwrap();
    let subscriber_batch = runtime
        .publication()
        .read_subscriber_stream(SubscriberResumeRequest::from_head(8))
        .unwrap();

    assert_eq!(subscriber_batch.patches, patch_batch.patches);
}
