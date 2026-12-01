use worth_store::physical_runtime::{PhysicalMutationAcknowledgment, RecordServingTerminalPosture};
use worth_store_formal_models::DurabilityRecoveryAction;

/// WAL-first: an acknowledgment proves its WAL fence and nothing more. The
/// mutation's pages and root reach media at a later checkpoint.
pub(super) fn map_physical_mutation_acknowledgment(
    acknowledgment: &PhysicalMutationAcknowledgment,
) -> [DurabilityRecoveryAction; 5] {
    assert!(acknowledgment.completed_breadth().record_count() > 0);
    assert!(acknowledgment.completed_breadth().data_effect_count() > 0);
    assert!(acknowledgment.completed_breadth().current_root_generation() > 0);
    [
        DurabilityRecoveryAction::WalAppendProposed,
        DurabilityRecoveryAction::WalAppendCompletedInMemory,
        DurabilityRecoveryAction::WalFenceRequested,
        DurabilityRecoveryAction::WalFenceCompleted,
        DurabilityRecoveryAction::PhysicalMutationAcknowledged,
    ]
}

/// A close that needs no inspection published every acknowledged WAL-first
/// mutation: it wrote and flushed their pages, then published the root.
pub(super) fn map_clean_close_publication(
    posture: RecordServingTerminalPosture,
) -> Option<[DurabilityRecoveryAction; 6]> {
    (posture == RecordServingTerminalPosture::NoInspectionRequired).then_some([
        DurabilityRecoveryAction::PageFlushRequested,
        DurabilityRecoveryAction::PageFlushCompleted,
        DurabilityRecoveryAction::CheckpointBegun,
        DurabilityRecoveryAction::CheckpointDurable,
        DurabilityRecoveryAction::DirectorySyncCompleted,
        DurabilityRecoveryAction::CheckpointPublished,
    ])
}
