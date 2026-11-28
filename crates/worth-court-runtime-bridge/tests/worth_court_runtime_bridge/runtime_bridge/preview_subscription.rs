//! A preview subscription consumes its exact session's live delivery.
use super::original_lowering::source;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_runtime_bridge::facade::*;
use worth_signal::facade::{ObservationPolicy, SignalGraph, SignalRuntime};

#[test]
fn serving_home_refuses_legacy_signal_operations_cleanly_before_and_after_drop() {
    let owner = BridgeConditionalRuntimeBuilder::with_signal_policy(
        source::runtime(),
        worth_signal::facade::SignalRuntimePolicy::operational(),
    )
    .unwrap()
    .seal()
    .unwrap();
    let bridge = owner.serving_bridge();
    let serial = SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    );
    let execution = ExecutionRequest::serial(&serial);
    let denial = source::admit(&bridge, source::planned(&bridge, execution), execution)
        .err()
        .expect("a serving Home requires the installed Signal services");
    assert_eq!(
        denial.kind(),
        BridgeExecutionBasisDenialKind::SignalDeclarationUnavailable
    );
    assert!(denial.detail().contains("require an unsealed runtime"));
    std::thread::spawn(move || drop(owner)).join().unwrap();

    let denial = source::admit(&bridge, source::planned(&bridge, execution), execution)
        .err()
        .expect("a serving facade cannot recreate its stopped Signal runtime");
    assert_eq!(
        denial.kind(),
        BridgeExecutionBasisDenialKind::SignalDeclarationUnavailable
    );
    assert!(denial.detail().contains("Signal runtime is stopped"));
}

#[test]
fn preview_subscription_closes_existing_consumers_when_the_preview_is_discarded() {
    let runtime = source::runtime();
    let signal = SignalRuntime::build_for::<()>(SignalGraph::new());
    let basis = signal
        .observe_signal_branch_basis(signal.current_branch())
        .unwrap();
    let branch = source::branch();
    let preview = runtime.begin_preview(
        BridgePreviewSessionIdentity::from_stable_name("live"),
        BridgePreviewBranchBinding::new(
            branch.clone(),
            BridgeSignalBranchIdentity::from_basis(&basis),
        ),
        source::snapshot(),
    );
    let request = || BridgeLiveSubscriptionRequest {
        signal_targets: Vec::new(),
        signal_policy: ObservationPolicy::meaningful_change(),
        relational_branch: Some(branch.clone()),
        delivery: BridgeLiveSubscriptionOptions {
            coalescing: DeliveryCoalescing::KeepLatest,
            backpressure: BackpressurePosture::DropOldest,
        },
    };
    assert!(matches!(
        preview.activate_subscription(&source::runtime(), request()),
        Err(BridgePreviewSubscriptionDenial::ForeignRuntime)
    ));
    let serial = SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    );
    let execution = ExecutionRequest::serial(&serial);
    let basis = source::admit(&runtime, source::planned(&runtime, execution), execution).unwrap();
    let mut foreign_signal = request();
    foreign_signal
        .signal_targets
        .push(BridgeLiveSignalTarget::from_request(basis.request()).unwrap());
    assert!(matches!(
        preview.activate_subscription(&runtime, foreign_signal),
        Err(BridgePreviewSubscriptionDenial::ForeignBranch)
    ));

    let active = preview.activate_subscription(&runtime, request()).unwrap();
    let consumer = active.add_consumer(None).unwrap();
    assert_eq!(
        active.preview_session_identity(),
        preview.session_identity()
    );
    assert!(!consumer.is_closed());
    preview.discard();
    assert!(consumer.is_closed());
    assert!(consumer.read().is_none());
    assert!(matches!(
        active.add_consumer(None),
        Err(BridgePreviewSubscriptionDenial::PreviewClosed)
    ));
}
