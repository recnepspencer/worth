use super::*;

#[test]
fn transferred_feedback_suppresses_identical_effect_and_refuses_aspect_drift() {
    let runtime = runtime_with_authority();
    let completion = admitted_authoritative_request_response_completion(
        &runtime,
        NodeId::new(520, 0),
        "feedback",
    );
    let admitted = runtime
        .admit_async_writeback(authoritative_writeback_request(&completion, "feedback"))
        .unwrap();
    let staged = runtime.stage_async_writeback_effect(&admitted).unwrap();
    let result = runtime.commit_async_writeback(&staged);
    let transferred = result.committed().unwrap().feedback_context();

    let identical = runtime
        .admit_async_writeback(
            authoritative_writeback_request(&completion, "feedback")
                .with_feedback(transferred.clone()),
        )
        .unwrap();
    let staged = runtime.stage_async_writeback_effect(&identical).unwrap();
    assert_eq!(
        runtime
            .commit_async_writeback(&staged)
            .noop()
            .unwrap()
            .noop_class(),
        BridgeAsyncWritebackNoopClass::CanonicalNoop,
    );

    let changed = runtime
        .admit_async_writeback(
            authoritative_writeback_request(&completion, "changed-patch")
                .with_feedback(transferred),
        )
        .unwrap();
    let staged = runtime.stage_async_writeback_effect(&changed).unwrap();
    assert_eq!(
        runtime
            .commit_async_writeback(&staged)
            .rejected()
            .unwrap()
            .rejected_class(),
        BridgeAsyncWritebackRejectedClass::LoopPreventionRejected,
    );
}
