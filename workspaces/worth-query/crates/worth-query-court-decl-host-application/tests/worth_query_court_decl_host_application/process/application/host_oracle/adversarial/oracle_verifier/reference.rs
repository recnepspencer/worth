//! Produce the memory-only reference snapshots and receipts.
use super::{
    build_id, host_observation, projection, receipts, requests, Arc, AtomicUsize, ExecutionRequest,
    Location, OracleHome, PlacementOpenConfig, StateProjection, BUILD_PRIMARY, FOLLOW_KEY,
    FOLLOW_VAL, PREFIX_KEY, PREFIX_VAL, TARGET_KEY, TARGET_VAL,
};
use host_observation::receipts::MutationProjection;

pub(in super::super) struct ReferenceSnapshots {
    pub before: StateProjection,
    pub after: StateProjection,
    pub after_follow: StateProjection,
    pub target_receipt: MutationProjection,
    pub follow_receipt: MutationProjection,
    pub drift_receipt: MutationProjection,
    _home: OracleHome,
}

pub(in super::super) fn build_reference(
    execution: &ExecutionRequest<'_, '_>,
) -> ReferenceSnapshots {
    let (reference, _) = host_observation::opening::open_with_placement(
        PlacementOpenConfig {
            location: Location::MemoryOnly,
            build: build_id(BUILD_PRIMARY),
            initialized: Arc::new(AtomicUsize::new(0)),
            contacts: Arc::new(AtomicUsize::new(0)),
            placement: None,
            limits: Default::default(),
        },
        execution,
    );
    assert!(requests::set(reference.runtime(), PREFIX_KEY, PREFIX_VAL)
        .receipt()
        .is_some());
    let before = projection::observe(reference.runtime(), execution);
    let target_out = requests::set(reference.runtime(), TARGET_KEY, TARGET_VAL);
    let target_receipt = receipts::observe(&target_out, &before.head);
    drop(target_out);
    let after = projection::observe(reference.runtime(), execution);
    let drift_out = requests::set(reference.runtime(), TARGET_KEY, TARGET_VAL + 77);
    let drift_receipt = receipts::observe(&drift_out, &before.head);
    drop(drift_out);
    let follow_out = requests::set(reference.runtime(), FOLLOW_KEY, FOLLOW_VAL);
    let follow_receipt = receipts::observe(&follow_out, &after.head);
    drop(follow_out);
    let after_follow = projection::observe(reference.runtime(), execution);
    ReferenceSnapshots {
        before,
        after,
        after_follow,
        target_receipt,
        follow_receipt,
        drift_receipt,
        _home: reference,
    }
}
