//! Preview activation binds to the exact admitted snapshot and session life.
use super::original_lowering::source;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_foundational::facade::{AspectKey, FieldKey};
use worth_runtime_bridge::facade::*;
use worth_signal::facade::{SignalGraph, SignalRuntime};

#[test]
fn preview_subscription_requires_its_exact_snapshot_and_tracks_discard() {
    let runtime = source::runtime();
    let host = SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    );
    let execution = ExecutionRequest::serial(&host);
    let snapshot = source::snapshot();
    let field = NormalizedSubscriptionSliceIntent::try_new_entity_field(
        "unused",
        AspectKey::new("empty").unwrap(),
        FieldKey::new("value").unwrap(),
        SubscriptionSliceKind::SignalField,
    )
    .unwrap();
    let declaration = runtime
        .declare_subscription(
            BridgeSubscriptionDeclarationFamilyKind::DetailExact,
            vec![field],
            BridgeSubscriptionDeliveryIntentClass::None,
        )
        .unwrap();
    let admitted = runtime
        .admit_subscription(
            &declaration,
            BridgeSubscriptionBasisRequest::snapshot(snapshot),
            execution,
        )
        .unwrap();
    let ready = runtime.prepare_subscription_activation(&admitted);
    let signal = SignalRuntime::build_for::<()>(SignalGraph::new());
    let basis = signal
        .observe_signal_branch_basis(signal.current_branch())
        .unwrap();
    let branches = BridgePreviewBranchBinding::new(
        source::branch(),
        BridgeSignalBranchIdentity::from_basis(&basis),
    );
    let foreign = runtime.begin_preview(
        BridgePreviewSessionIdentity::from_stable_name("foreign"),
        branches.clone(),
        TruthSnapshotIdentity::from_relational_snapshot(RelationalBridgeSnapshotIdentityParts::new(
            1, 2,
        )),
    );
    assert!(foreign.activate_subscription(ready.clone()).is_none());

    let preview = runtime.begin_preview(
        BridgePreviewSessionIdentity::from_stable_name("matching"),
        branches,
        snapshot,
    );
    let active = preview.activate_subscription(ready).unwrap();
    let liveness = preview.liveness_observer();
    assert_eq!(active.preview_session_identity(), preview.session_identity());
    assert!(liveness.admit_active_session().is_some());
    preview.discard();
    assert!(liveness.admit_active_session().is_none());
}
