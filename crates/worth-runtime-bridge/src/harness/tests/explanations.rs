use super::support::{build_runtime, build_runtime_with_aspects};
use crate::facade::{
    BridgeRouteRecordEntityIdentity as RouteEntityIdentity, BridgeRouteRequest,
    FineGrainedMatchStatus, SliceWideningPolicy, SubscriptionSliceKind, TruthDeltaSurfaceKind,
};
use crate::harness::fixtures::RecordingSignalBridgeSink;
#[test]
fn bridge_route_explanation_reconstructs_patch_to_invalidation_mapping() {
    let serial_request = crate::policy::BridgeExecutionPolicyBaseline::operational()
        .serial_request(worth_execution::CancellationToken::new(), None);
    let execution = worth_execution::ExecutionRequest::serial(&serial_request);

    let truth = ProfileTruth::new(execution);
    let field = ProfileTruth::field();
    let runtime = build_runtime(
        truth.native.source.clone(),
        RecordingSignalBridgeSink::default(),
        vec![ProfileTruth::widening_mapping()],
    );

    let route = runtime
        .plan_committed_patch(
            BridgeRouteRequest::for_commit(truth.commit.clone()),
            execution,
        )
        .expect("bridge should plan route for explanation reconstruction");
    runtime
        .deliver_invalidation(route, execution)
        .expect("bridge should deliver route before explanation reconstruction");

    let explanation = runtime
        .diagnostics()
        .explain_last_route_record()
        .expect("bridge should explain the last canonical route record");

    assert_eq!(explanation.route_entries().len(), 1);
    assert_eq!(explanation.invalidation_targets().len(), 1);
    assert_eq!(
        explanation.snapshot_identity().canonical_label(),
        truth.observation.snapshot_identity().canonical_label()
    );
    let entry = &explanation.route_entries()[0];
    assert!(matches!(
        entry.entity_identity(),
        RouteEntityIdentity::RelationalRecord(_)
    ));
    assert_eq!(entry.aspect_key().as_str(), "profile");
    assert_eq!(
        entry.target_canonical_basis(),
        expected_field_target_basis(&field),
    );
    assert_eq!(
        entry
            .target()
            .field_locator()
            .expect("route diagnostics should retain typed target field locator")
            .field_path()
            .fields()[0]
            .as_str(),
        "title"
    );
    assert!(!entry.target().projection_mask().is_whole_aspect());
    assert_eq!(
        entry.source_target().surface_kind(),
        TruthDeltaSurfaceKind::EntityField
    );
    assert_eq!(entry.mapping_id().as_str(), "profile-surface-widening");
    assert_eq!(entry.signal_scope(), "signal.profile.widening");
    assert_eq!(
        explanation.invalidation_targets()[0].signal_scope(),
        "signal.profile.widening"
    );
}
#[test]
fn bridge_route_explanation_exposes_fine_grained_match_status() {
    let serial_request = crate::policy::BridgeExecutionPolicyBaseline::operational()
        .serial_request(worth_execution::CancellationToken::new(), None);
    let execution = worth_execution::ExecutionRequest::serial(&serial_request);

    let truth = ProfileTruth::new(execution);
    let name_field = ProfileTruth::field();
    let runtime = build_runtime_with_aspects(
        truth.native.source.clone(),
        RecordingSignalBridgeSink::default(),
        vec![ProfileTruth::mapping()],
        vec![ProfileTruth::aspect_mapping()],
    );

    let route = runtime
        .plan_committed_patch(
            BridgeRouteRequest::for_commit(truth.commit.clone()),
            execution,
        )
        .expect("bridge should plan route with fine-grained aspect registration");
    runtime
        .deliver_invalidation(route, execution)
        .expect("bridge should deliver route before explanation reconstruction");

    let explanation = runtime
        .diagnostics()
        .explain_last_route_record()
        .expect("bridge should explain the last canonical route record");

    let entry = &explanation.route_entries()[0];
    assert_eq!(
        entry.truth_surface_kind(),
        TruthDeltaSurfaceKind::EntityField
    );
    assert_eq!(
        entry.fine_grained_match_status(),
        FineGrainedMatchStatus::Matched
    );
    assert_eq!(
        entry.aspect_registration_id().map(|id| id.as_str()),
        Some("profile-title-field")
    );
    assert_eq!(
        entry.subscription_slice_kind(),
        Some(&SubscriptionSliceKind::SignalField)
    );
    assert_eq!(
        entry.slice_widening_policy(),
        Some(SliceWideningPolicy::Disallow)
    );
    assert_eq!(explanation.subscription_slices().len(), 1);
    assert_eq!(
        explanation.subscription_slices()[0].slice_kind(),
        &SubscriptionSliceKind::SignalField
    );
    assert_eq!(
        explanation.subscription_slices()[0].native_target_basis(),
        expected_field_target_basis(&name_field),
    );
}

fn expected_field_target_basis(field: &worth_foundational::facade::FieldKey) -> String {
    let field = field.as_str();
    format!(
        "committed-patch-target|locator=version=bridge.committed-patch-target.v1;domain=locator;entries=[locus=named:aspect_field.aspect_key,kind=locator,value=exact-text:profile;locus=named:aspect_field.authority,kind=locator,value=exact-text:authoritative;locus=named:aspect_field.field_path,kind=locator,value=exact-text:{field};locus=named:aspect_field.kind,kind=locator,value=exact-text:aspect]|mutation-mask=version=bridge.committed-patch-target.v1;domain=aspect-mask;entries=[locus=named:profile.mutation.field.{field},kind=mask,value=exact-text:{field}]|projection-mask=version=bridge.committed-patch-target.v1;domain=aspect-mask;entries=[locus=named:profile.projection.field.{field},kind=mask,value=exact-text:{field}]|kind=entity-field"
    )
}

use crate::harness::fixtures::ProfileTruth;
