use super::{ReconciledOperationFate, ReconciledOperationFates, RecoveryOperationFate};
use crate::{ImmutablePhysicalRedoPlan, VerifiedOrderedRootEdge, VerifiedOrderedRootHistory};
use worth_store_physical_format::PersistedPhysicalRecoveryOperation;

pub fn reconcile_materialized_operation_fates(
    fates: ReconciledOperationFates,
    redo: &ImmutablePhysicalRedoPlan,
    history: Option<&VerifiedOrderedRootHistory>,
) -> ReconciledOperationFates {
    let operations = fates
        .into_operations()
        .into_vec()
        .into_iter()
        .map(|fate| promote_if_fully_materialized(fate, redo, history))
        .collect::<Vec<_>>();
    ReconciledOperationFates::from_operations(operations)
}

fn promote_if_fully_materialized(
    fate: ReconciledOperationFate,
    redo: &ImmutablePhysicalRedoPlan,
    history: Option<&VerifiedOrderedRootHistory>,
) -> ReconciledOperationFate {
    if fate.fate() != RecoveryOperationFate::Indeterminate {
        return fate;
    }
    let identity = fate.identity().idempotency();
    if redo.operation_group_is_fully_materialized(identity)
        || history.is_some_and(|history| published_repack(identity, redo, history))
    {
        fate.with_fate(RecoveryOperationFate::DurableUnacknowledged)
    } else {
        fate
    }
}

// A membership-only repack has no page decisions. Its own serialized root
// step must appear in the independently verified checkpoint-to-selected walk.
fn published_repack(
    operation: [u8; 32],
    redo: &ImmutablePhysicalRedoPlan,
    history: &VerifiedOrderedRootHistory,
) -> bool {
    let Some(projection) = redo.projections().iter().find(|projection| {
        projection.operation() == operation
            && projection.group().member_count() == 1
            && projection.materialization().operation()
                == &PersistedPhysicalRecoveryOperation::SealedPagesVacated
    }) else {
        return false;
    };
    history.edges().iter().any(|edge| {
        matches!(edge, VerifiedOrderedRootEdge::Ordinary(step)
            if step.operation() == operation
                && step.group() == projection.group()
                && Some(step.redo_sha256()) == projection.semantics_admitted_redo_sha256())
    })
}
