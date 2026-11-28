//! Original request funds publication and out-of-gate eviction custody.
use super::*;

pub(super) fn admit_storage(
    execution: &ExecutionRequest<'_, '_>,
) -> Result<Arc<WorthQueryLiveCommitBatchCell>, WorthQueryLiveAdmissionDenial> {
    let allocation = SourceFactsAllocation::open(execution)?;
    allocation.claim_arc::<WorthQueryLiveCommitBatchCell>(execution)?;
    Ok(Arc::new(WorthQueryLiveCommitBatchCell {
        batch: OnceLock::new(),
        allocation_custody: Some(allocation),
    }))
}

pub(super) fn reserve_partition(
    partition: &mut WorthQueryLiveProductPartition,
    configured_batch_capacity: usize,
) -> Result<(), &'static str> {
    if partition.retired {
        return Err("the product live-delivery occurrence is retired");
    }
    if partition.opening_count != 0 {
        return Err("a managed predicate opening owns the selected image");
    }
    if partition.reservation_live {
        return Err("a product live-delivery reservation is already active");
    }
    if configured_batch_capacity == 0 {
        return Err("live delivery has no bounded capacity for this commit batch");
    }
    partition
        .next_sequence
        .checked_add(1)
        .ok_or("live delivery sequence space is exhausted")?;
    partition.reservation_live = true;
    Ok(())
}
