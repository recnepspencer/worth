//! The original request can stop replay verification and checkpoint decoding.
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_relational::facade::{
    durability::{RelationalNativeCheckpoint, RelationalRecoveryStop},
    transactions::RelationalExecutionDenialCause as Cause,
};
use worth_testkit_relational::durable_publication::memory_runtime;

#[test]
fn cancelled_checkpoint_restore_consults_before_decoding_corrupt_bytes() {
    let mut target = memory_runtime();
    let before = format!("{target:#?}");
    let cancellation = CancellationSource::new();
    cancellation.cancel();
    let host =
        SerialRequest::from_memory(SerialMemoryBudget::new(None), cancellation.token(), None);
    let corrupt = RelationalNativeCheckpoint::from_untrusted_bytes(vec![0xff]);
    assert_eq!(
        target
            .durability_recovery()
            .restore_native_checkpoint(
                &ExecutionRequest::serial(&host),
                &corrupt,
                worth_testkit_relational::cold_recovery::members_source(&corrupt),
            )
            .unwrap_err(),
        RelationalRecoveryStop::Request(Cause::Cancelled),
    );
    assert_eq!(
        format!("{target:#?}"),
        before,
        "entry stop changed target or diagnostics"
    );
}
