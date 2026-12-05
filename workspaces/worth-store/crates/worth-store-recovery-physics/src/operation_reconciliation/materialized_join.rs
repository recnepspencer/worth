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
// step (or member inside a collapsed ordinary run) must appear in the
// independently verified checkpoint-to-selected walk.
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
    let mut record_if_repack = |operation: [u8; 32], group, redo_sha256| {
        if repacks.get(&operation).is_some_and(|projection| {
            group == projection.group()
                && Some(redo_sha256) == projection.semantics_admitted_redo_sha256()
        }) {
            materialized.push(operation);
        }
    };
    for edge in history.edges() {
        match edge {
            VerifiedOrderedRootEdge::Ordinary(step) => {
                record_if_repack(step.operation(), step.group(), step.redo_sha256());
            }
            VerifiedOrderedRootEdge::OrdinaryRun(run) => {
                for member in run.members() {
                    record_if_repack(member.operation(), member.group(), member.redo_sha256());
                }
            }
            _ => {}
        }
    }
}
