use super::super::runtime;
use crate::facade::{
    BackpressurePosture, BridgeLiveAcknowledgementDenial, BridgeLiveDeliveryCause,
    BridgeLiveMissedDeliveries, BridgeLiveSignalTarget, BridgeLiveSubscriptionOptions,
    BridgeLiveSubscriptionRequest, BridgeLiveSubscriptionWake, BridgeMixedCauseOrderFamilyKind,
    BridgeMixedCauseOrdering, BridgeMixedCauseOrderingInput, BridgeMixedCauseOrderingLaneKind,
    BridgeMixedCauseOrderingRequest, BridgeRuntimePolicy, DeliveryCoalescing, RuntimeBridge,
    TruthBranchIdentity, TruthCommitIdentity,
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use worth_execution::ExecutionRequest;
use worth_signal::facade::{
    Aspect, AspectMask, AspectVersion, ChangedRegion, EvaluationContext, KeyedRecipe,
    NodeEvaluationResult, ObservationPolicy, PartitionSubscription, Recipe,
};

const VALUE: Aspect = Aspect::new(0);
const OTHER: Aspect = Aspect::new(1);
const FAMILY: &str = "live-observed-value";

fn request(
    target: BridgeLiveSignalTarget,
    coalescing: DeliveryCoalescing,
    backpressure: BackpressurePosture,
) -> BridgeLiveSubscriptionRequest {
    BridgeLiveSubscriptionRequest {
        signal_targets: vec![target],
        signal_policy: ObservationPolicy::meaningful_change(),
        relational_branch: None,
        delivery: BridgeLiveSubscriptionOptions {
            coalescing,
            backpressure,
        },
    }
}

fn version_recipe(
    bridge: &RuntimeBridge,
    value: Arc<AtomicU64>,
) -> crate::facade::BridgeSignalRecipe<
    impl for<'a> Fn(
            &mut EvaluationContext<'a, ()>,
        ) -> Result<AspectVersion, worth_signal::facade::SignalError>
        + Sync
        + use<>,
> {
    bridge
        .register_signal_recipe(Recipe::new(
            FAMILY,
            (),
            move |_: &mut EvaluationContext<'_, ()>| {
                Ok(AspectVersion::from_updates([(
                    VALUE,
                    value.load(Ordering::Relaxed),
                )]))
            },
        ))
        .unwrap()
}

fn observer_count(bridge: &RuntimeBridge) -> usize {
    bridge
        .signal_runtime_custody
        .with_runtime(|signal| signal.observation_summary().active_observer_count)
        .unwrap()
}

#[test]
fn signal_commit_wakes_matching_policy_and_meaningful_change_cuts_off_equal_output() {
    let bridge = runtime(BridgeRuntimePolicy::default());
    let serial = crate::snapshot::test_serial_request();
    let execution = ExecutionRequest::serial(&serial);
    let value = Arc::new(AtomicU64::new(1));
    let recipe = version_recipe(&bridge, value.clone());
    let binding = bridge
        .bind_signal_recipe(&recipe, KeyedRecipe::new(FAMILY, "a"))
        .unwrap();
    bridge.evaluate_signal_recipe(&binding, execution).unwrap();

    let wake = Arc::new(BridgeLiveSubscriptionWake::default());
    let subscribe = |policy| {
        bridge
            .subscribe(BridgeLiveSubscriptionRequest {
                signal_policy: policy,
                ..request(
                    binding.live_subscription_target(),
                    DeliveryCoalescing::KeepLatest,
                    BackpressurePosture::DropOldest,
                )
            })
            .unwrap()
    };
    let meaningful = subscribe(ObservationPolicy::meaningful_change());
    let recomputed = subscribe(ObservationPolicy::recomputed());
    let visited = subscribe(ObservationPolicy::visited());
    let meaningful_cursor = meaningful.add_consumer(Some(wake.clone())).unwrap();
    let recomputed_cursor = recomputed.add_consumer(None).unwrap();
    let visited_cursor = visited.add_consumer(None).unwrap();
    let generation = wake.generation();

    bridge
        .invalidate_signal_recipe(&binding, VALUE, vec![])
        .unwrap();
    bridge.evaluate_signal_recipe(&binding, execution).unwrap();
    assert_eq!(wake.generation(), generation);
    assert!(meaningful_cursor.read().is_none());
    assert_eq!(recomputed_cursor.read().unwrap().deliveries().len(), 1);
    assert_eq!(visited_cursor.read().unwrap().deliveries().len(), 1);

    value.store(2, Ordering::Relaxed);
    bridge
        .invalidate_signal_recipe(&binding, VALUE, vec![])
        .unwrap();
    bridge.evaluate_signal_recipe(&binding, execution).unwrap();
    assert_ne!(wake.generation(), generation);
    assert_eq!(
        wake.wait_since(generation, std::time::Duration::ZERO),
        Some(wake.generation())
    );
    let delivery = meaningful_cursor.read().unwrap();
    assert_eq!(
        delivery.deliveries()[0].cause(),
        &BridgeLiveDeliveryCause::Signal(Box::new([binding.node()]))
    );
}

#[test]
fn partition_and_aspect_select_the_committed_signal_output() {
    let bridge = runtime(BridgeRuntimePolicy::default());
    let serial = crate::snapshot::test_serial_request();
    let execution = ExecutionRequest::serial(&serial);
    let change = Arc::new(Mutex::new(("a", AspectVersion::from_updates([(VALUE, 1)]))));
    let output = change.clone();
    let recipe = bridge
        .register_signal_recipe(
            Recipe::new(FAMILY, (), move |_: &mut EvaluationContext<'_, ()>| {
                let (partition, version) = *output.lock().unwrap();
                Ok(NodeEvaluationResult::from_version(version)
                    .with_changed_region(ChangedRegion::new(partition)))
            })
            .partition_scopes([
                PartitionSubscription::whole_partition("a"),
                PartitionSubscription::whole_partition("b"),
            ]),
        )
        .unwrap();
    let binding = bridge
        .bind_signal_recipe(&recipe, KeyedRecipe::new(FAMILY, "a"))
        .unwrap();
    bridge.evaluate_signal_recipe(&binding, execution).unwrap();
    let target = binding.live_subscription_target().with_partition(
        PartitionSubscription::whole_partition("a"),
        AspectMask::from(VALUE),
    );
    let subscription = bridge
        .subscribe(request(
            target,
            DeliveryCoalescing::KeepLatest,
            BackpressurePosture::DropOldest,
        ))
        .unwrap();
    let consumer = subscription.add_consumer(None).unwrap();

    for (aspect, partition, version) in [(VALUE, "b", 2), (OTHER, "a", 3), (VALUE, "a", 4)] {
        {
            let mut change = change.lock().unwrap();
            *change = (partition, change.1.with(aspect, version));
        }
        bridge
            .invalidate_signal_recipe(&binding, aspect, vec![ChangedRegion::new(partition)])
            .unwrap();
        bridge.evaluate_signal_recipe(&binding, execution).unwrap();
        assert_eq!(
            consumer.read().is_some(),
            version == 4,
            "aspect {aspect:?}, partition {partition}"
        );
    }
}

#[test]
fn slow_consumer_backpressure_is_bounded_and_fanout_shares_payloads() {
    let bridge = runtime(BridgeRuntimePolicy::default());
    let serial = crate::snapshot::test_serial_request();
    let execution = ExecutionRequest::serial(&serial);
    let value = Arc::new(AtomicU64::new(0));
    let recipe = version_recipe(&bridge, value.clone());
    let binding = bridge
        .bind_signal_recipe(&recipe, KeyedRecipe::new(FAMILY, "a"))
        .unwrap();

    bridge.evaluate_signal_recipe(&binding, execution).unwrap();
    for (coalescing, posture, expected, missed) in [
        (
            DeliveryCoalescing::KeepLatest,
            BackpressurePosture::DropOldest,
            &[3][..],
            BridgeLiveMissedDeliveries {
                coalesced: 2,
                ..Default::default()
            },
        ),
        (
            DeliveryCoalescing::BoundedBatch(2),
            BackpressurePosture::OverflowMarker,
            &[3],
            BridgeLiveMissedDeliveries {
                overflowed: 2,
                ..Default::default()
            },
        ),
        (
            DeliveryCoalescing::BoundedBatch(2),
            BackpressurePosture::DropOldest,
            &[2, 3],
            BridgeLiveMissedDeliveries {
                dropped_oldest: 1,
                ..Default::default()
            },
        ),
        (
            DeliveryCoalescing::BoundedBatch(2),
            BackpressurePosture::BlockOrReject,
            &[1, 2],
            BridgeLiveMissedDeliveries {
                rejected: 1,
                ..Default::default()
            },
        ),
    ] {
        let subscription = bridge
            .subscribe(request(
                binding.live_subscription_target(),
                coalescing,
                posture,
            ))
            .unwrap();
        let fast = subscription.add_consumer(None).unwrap();
        let slow = subscription.add_consumer(None).unwrap();
        let mut fast_missed = None;

        for _ in 0..3 {
            value.fetch_add(1, Ordering::Relaxed);
            bridge
                .invalidate_signal_recipe(&binding, VALUE, vec![])
                .unwrap();
            bridge.evaluate_signal_recipe(&binding, execution).unwrap();
            let batch = fast.read().unwrap();
            fast_missed = Some(batch.missed());
            if let Some(delivery) = batch.deliveries().last() {
                assert!(slow
                    .read()
                    .unwrap()
                    .deliveries()
                    .iter()
                    .any(|shared| Arc::ptr_eq(shared, delivery)));
            }
            assert_eq!(
                slow.acknowledge(&batch),
                Err(BridgeLiveAcknowledgementDenial::ForeignConsumer)
            );
            fast.acknowledge(&batch).unwrap();
            assert!(fast.read().is_none());
        }

        let slow_batch = slow.read().unwrap();
        let sequences: Vec<_> = slow_batch
            .deliveries()
            .iter()
            .map(|entry| entry.sequence())
            .collect();
        assert_eq!(sequences, expected);
        assert_eq!(slow_batch.missed(), missed);
        assert_eq!(fast_missed.unwrap().rejected, missed.rejected);
        assert_eq!(slow.read().unwrap().missed(), missed);
        slow.acknowledge(&slow_batch).unwrap();
        assert!(slow.read().is_none());

        value.fetch_add(1, Ordering::Relaxed);
        bridge
            .invalidate_signal_recipe(&binding, VALUE, vec![])
            .unwrap();
        bridge.evaluate_signal_recipe(&binding, execution).unwrap();
        assert_eq!(slow.read().unwrap().deliveries()[0].sequence(), 4);
    }
}

#[test]
fn mixed_live_causes_use_m17_order_independent_of_source_arrival_order() {
    let bridge = runtime(BridgeRuntimePolicy::default());
    let serial = crate::snapshot::test_serial_request();
    let execution = ExecutionRequest::serial(&serial);
    let recipe = version_recipe(&bridge, Arc::new(AtomicU64::new(1)));
    let binding = bridge
        .bind_signal_recipe(&recipe, KeyedRecipe::new(FAMILY, "a"))
        .unwrap();

    let request = BridgeLiveSubscriptionRequest {
        relational_branch: Some(TruthBranchIdentity::from_relational_branch_id("analysis")),
        ..request(
            binding.live_subscription_target(),
            DeliveryCoalescing::BoundedBatch(4),
            BackpressurePosture::DropOldest,
        )
    };
    let subscription = bridge.subscribe(request).unwrap();
    let first = subscription.add_consumer(None).unwrap();
    let second = subscription.add_consumer(None).unwrap();
    bridge.evaluate_signal_recipe(&binding, execution).unwrap();
    bridge
        .route(
            TruthCommitIdentity::from_relational_commit_id(40),
            execution,
        )
        .unwrap();

    let batch = first.read().unwrap();
    assert!(matches!(
        batch.deliveries()[0].cause(),
        BridgeLiveDeliveryCause::Signal(_)
    ));
    let ordering = batch.order_causes(vec![]);
    assert_eq!(
        ordering.ordered()[0].family_kind(),
        BridgeMixedCauseOrderFamilyKind::TruthPatch
    );
    assert_eq!(
        ordering.ordered()[1].family_kind(),
        BridgeMixedCauseOrderFamilyKind::SignalObservation
    );
    let reverse = batch
        .deliveries()
        .iter()
        .rev()
        .cloned()
        .map(BridgeMixedCauseOrderingInput::Live)
        .collect();
    assert_eq!(
        ordering,
        BridgeMixedCauseOrdering::order(&BridgeMixedCauseOrderingRequest::new(
            BridgeMixedCauseOrderingLaneKind::Authoritative,
            reverse,
        ))
    );
    first.acknowledge(&batch).unwrap();
    assert_eq!(first.acknowledged_resume_basis().unwrap().commit.0, 40);
    assert!(second.acknowledged_resume_basis().is_none());
    let second_batch = second.read().unwrap();
    assert_eq!(second_batch.resume_basis(), batch.resume_basis());
    second.acknowledge(&second_batch).unwrap();
    assert_eq!(
        second.acknowledged_resume_basis(),
        first.acknowledged_resume_basis()
    );
}

#[test]
fn unsubscribe_and_last_bridge_drop_detach_the_native_listener() {
    let bridge = runtime(BridgeRuntimePolicy::default());
    let recipe = version_recipe(&bridge, Arc::new(AtomicU64::new(1)));
    let binding = bridge
        .bind_signal_recipe(&recipe, KeyedRecipe::new(FAMILY, "a"))
        .unwrap();
    let subscribe = || {
        bridge
            .subscribe(request(
                binding.live_subscription_target(),
                DeliveryCoalescing::KeepLatest,
                BackpressurePosture::DropOldest,
            ))
            .unwrap()
    };
    let initial = observer_count(&bridge);

    let explicit = subscribe();
    let implicit = subscribe();
    let retained_custody = bridge.signal_runtime_custody.clone();
    assert_eq!(observer_count(&bridge), initial + 2);
    retained_custody
        .with_runtime(|_| explicit.unsubscribe())
        .unwrap();
    assert_eq!(observer_count(&bridge), initial + 1);

    let wake = Arc::new(BridgeLiveSubscriptionWake::default());
    let cursor = implicit.add_consumer(Some(wake.clone())).unwrap();
    let generation = wake.generation();
    let peer = bridge.clone();
    drop(bridge);
    assert!(!cursor.is_closed());
    drop(peer);
    assert!(cursor.is_closed());
    assert_ne!(wake.generation(), generation);
    assert_eq!(
        retained_custody
            .with_runtime(|runtime| runtime.observation_summary().active_observer_count)
            .unwrap(),
        initial
    );
}
