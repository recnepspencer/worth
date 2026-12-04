use std::collections::BTreeMap;

use super::{ReconciledOperationFate, ReconciledOperationFates, RecoveryOperationFate};
use crate::{ImmutablePhysicalRedoPlan, VerifiedOrderedRootEdge, VerifiedOrderedRootHistory};
use worth_store_physical_format::PersistedPhysicalRecoveryOperation;

pub fn reconcile_materialized_operation_fates(
    fates: ReconciledOperationFates,
    redo: &ImmutablePhysicalRedoPlan,
    history: Option<&VerifiedOrderedRootHistory>,
) -> ReconciledOperationFates {
    let mut materialized = redo.materialized_operations();
    if let Some(history) = history {
        extend_published_repacks(redo, history, &mut materialized);
    }
    materialized.sort_unstable();
    let operations = fates
        .into_operations()
        .into_vec()
        .into_iter()
        .map(|fate| promote_if_fully_materialized(fate, &materialized))
        .collect::<Vec<_>>();
    ReconciledOperationFates::from_operations(operations)
}

fn promote_if_fully_materialized(
    fate: ReconciledOperationFate,
    materialized: &[[u8; 32]],
) -> ReconciledOperationFate {
    if fate.fate() != RecoveryOperationFate::Indeterminate {
        return fate;
    }
    let identity = fate.identity().idempotency();
    if materialized.binary_search(&identity).is_ok() {
        fate.with_fate(RecoveryOperationFate::DurableUnacknowledged)
    } else {
        fate
    }
}

// A membership-only repack has no page decisions. Its own serialized root
// step must appear in the independently verified checkpoint-to-selected walk.
fn extend_published_repacks(
    redo: &ImmutablePhysicalRedoPlan,
    history: &VerifiedOrderedRootHistory,
    materialized: &mut Vec<[u8; 32]>,
) {
    let mut repacks = BTreeMap::new();
    for projection in redo.projections() {
        if projection.group().member_count() == 1
            && projection.materialization().operation()
                == &PersistedPhysicalRecoveryOperation::SealedPagesVacated
        {
            repacks.entry(projection.operation()).or_insert(projection);
        }
    }
    if repacks.is_empty() {
        return;
    }
    for edge in history.edges() {
        if let VerifiedOrderedRootEdge::Ordinary(step) = edge
            && repacks.get(&step.operation()).is_some_and(|projection| {
                step.group() == projection.group()
                    && Some(step.redo_sha256()) == projection.semantics_admitted_redo_sha256()
            })
        {
            materialized.push(step.operation());
        }
    }
}
