use worth_execution::CancellationSource;
use worth_execution::CancellationToken;
use worth_execution::ExecutionRequest;
use worth_execution::ExecutionResourceLease;
use worth_execution::LeaseRequest;
use worth_foundational::DeterminismContract;
use worth_foundational::ExecutionBudget;
use worth_foundational::ExecutionPosture;
use worth_foundational::ExecutionRequestPolicy;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::identity::PartitionId;
use worth_runtime_bridge::facade::{BridgeRetainedTouchScope, BridgeRetainedTouchScopeDenial};
pub fn lease(memory: Option<u64>) -> ExecutionResourceLease<'static> {
    ExecutionResourceLease::serial(LeaseRequest {
        policy: ExecutionRequestPolicy::new(
            ExecutionPosture::Serial,
            DeterminismContract::CanonicalBitwise,
            ExecutionBudget::new(std::num::NonZeroUsize::MIN, memory, None),
        ),
        cancellation: CancellationToken::new(),
        deadline: None,
    })
    .unwrap()
}
pub fn entity(n: u64) -> EntityId {
    EntityId::new(PartitionId(1), n, 0)
}
#[test]
fn original_watch_backing_is_shared_and_successor_allocation_refuses_without_releasing_it() {
    let lease = lease(Some(32 * 1024));
    let request = ExecutionRequest::leased(&lease);
    let original =
        BridgeRetainedTouchScope::extend(&request, None, [entity(1)].into_iter(), false, None)
            .unwrap();
    let held = lease.charged_memory_bytes();
    assert!(held > 0);
    let clone = original.clone();
    assert_eq!(lease.charged_memory_bytes(), held);
    let denied = BridgeRetainedTouchScope::extend(
        &request,
        Some(&original),
        [entity(2)].into_iter(),
        false,
        Some(1),
    );
    assert!(matches!(
        denied,
        Err(BridgeRetainedTouchScopeDenial::Capacity)
    ));
    assert_eq!(
        original.entities().iter().copied().collect::<Vec<_>>(),
        [entity(1)]
    );
    assert_eq!(lease.charged_memory_bytes(), held);
    let full = lease
        .reserve_memory(lease.available_memory_bytes().unwrap())
        .unwrap();
    let stop = CancellationSource::new();
    let child = lease.controlled_child(stop.token(), None);
    stop.cancel();
    let cancelled = BridgeRetainedTouchScope::extend(
        &ExecutionRequest::leased(&child),
        Some(&original),
        [entity(2)].into_iter(),
        false,
        None,
    );
    assert!(matches!(
        cancelled,
        Err(BridgeRetainedTouchScopeDenial::Request(
            worth_execution::MapKernelStop::Cancelled
        ))
    ));
    assert_eq!(lease.charged_memory_bytes(), 32 * 1024);
    drop(full);
    let successor = BridgeRetainedTouchScope::extend(
        &request,
        Some(&original),
        [entity(2)].into_iter(),
        false,
        None,
    )
    .unwrap();
    assert_eq!(
        (*successor.entities()).iter().copied().collect::<Vec<_>>(),
        [entity(1), entity(2)]
    );
    assert!(lease.charged_memory_bytes() > held);
    drop(successor);
    drop(original);
    assert_eq!(lease.charged_memory_bytes(), held);
    drop(clone);
    assert_eq!(lease.charged_memory_bytes(), 0);
}
