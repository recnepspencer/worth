//! Checkpoint chunks a Home staged but never published are released when it
//! reopens, not held until its next checkpoint.
use crate::facade::ApplicationHomeCloseOutcome;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use worth_execution::{
    CancellationSource, ExecutionImmutableBytes, ExecutionRequest, SerialMemoryBudget,
    SerialRequest,
};
use worth_relational::facade::durability::RelationalDurableMemberLocator;
use worth_store::physical_runtime::{
    AnchoredRecordName, AnchoredRecordStagingReclamation, PhysicalMutationDeadline,
};
use worth_store_relational::RelationalCheckpointStaging;

fn deadline() -> PhysicalMutationDeadline {
    PhysicalMutationDeadline::after_milliseconds(30_000).unwrap()
}

#[test]
fn reopening_releases_chunks_an_abandoned_checkpoint_staging_session_left() {
    let directory = tempfile::tempdir().unwrap();
    let request = SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    );
    let execution = ExecutionRequest::serial(&request);
    let placement = crate::open::physical_admission::placement();
    let home = super::lifecycle::open(directory.path(), &execution);
    {
        let records = home.context.serving.anchored_records().unwrap();
        let mut staging = RelationalCheckpointStaging::begin(
            &records,
            AnchoredRecordName::new(crate::registry::CHECKPOINT_ANCHOR).unwrap(),
            0,
            placement,
            deadline(),
        )
        .unwrap();
        for seed in 0..3_u8 {
            let bytes: Box<[u8]> = vec![seed; 96 << 10].into();
            let locator = RelationalDurableMemberLocator {
                sha256: Sha256::digest(&bytes).into(),
                length: bytes.len() as u64,
            };
            let chunk = ExecutionImmutableBytes::from_external_bytes(Arc::new(bytes));
            staging
                .stage_isolated_chunk(&records, locator, chunk, None)
                .unwrap();
        }
        // Neither finalized nor aborted: the durable state a capture
        // interrupted between chunks leaves behind.
        drop(staging);
    }
    assert!(matches!(
        home.close(&execution),
        ApplicationHomeCloseOutcome::Closed { .. }
    ));

    let home = super::lifecycle::open(directory.path(), &execution);
    let records = home.context.serving.anchored_records().unwrap();
    assert_eq!(
        records
            .reclaim_abandoned_staging(placement, deadline())
            .unwrap(),
        AnchoredRecordStagingReclamation::Nothing,
        "the reopen already released every staged chunk"
    );
    drop(records);
    assert!(matches!(
        home.close(&execution),
        ApplicationHomeCloseOutcome::Closed { .. }
    ));
}
