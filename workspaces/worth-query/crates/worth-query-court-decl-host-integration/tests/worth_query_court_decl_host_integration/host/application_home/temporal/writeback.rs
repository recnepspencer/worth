//! The installed conditional clock issues a writeback source from actual computation.
use super::*;
use worth_foundational::facade::{AspectKey, AspectValue};
use worth_query_host::facade::writeback::{
    BridgeWritebackEffectClass, BridgeWritebackEffectIntent, BridgeWritebackIdempotenceClass,
};

#[test]
fn conditional_clock_writeback_uses_the_computed_native_source() {
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = with_bootstrap_advancement_from_request(execution, |phase| {
        temporal::directory::memory_request().open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap();

    let app = home.runtime();
    let installed = app.conditional::<TemporalConditional>().unwrap();
    let clock = &installed.as_ref().as_ref().unwrap().clock;
    let selected = app
        .with_host_advancement(|phase| app.on_branch(app.current_world()).select(&phase).unwrap())
        .unwrap();
    let mut port = selected.conditional_clock(&execution, clock).unwrap();
    let primary_graph::WorthQueryConditionalClockObservationOutcome::Accepted(observed) =
        port.observe_for_writeback(&execution)
    else {
        panic!("the installed conditional wake did not execute");
    };
    assert_eq!(observed.committed_operation_count(), 1);
    let [source] = observed.writeback_sources() else {
        panic!("the computed wake must supply exactly one writeback source");
    };
    drop(port);
    let patch = BridgeWritebackEffectIntent::validated_scalar_patch(
        BridgeWritebackEffectClass::AspectReconciliation,
        AspectKey::new("conditional-summary").unwrap(),
        AspectValue::String("ready".into()),
    )
    .unwrap();
    home.primary_graph()
        .prepare_conditional_writeback(
            source,
            patch,
            BridgeWritebackIdempotenceClass::RequireSemanticNoopSuppression,
        )
        .expect("conditional writeback stages with its retained native source after clock release");
    drop(observed);
    drop(home);
}
