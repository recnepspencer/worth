//! Retirement of bindings rebuilt at reopen.
//!
//! A recovered WAL-bound binding has no live owner to terminalize it. Once the
//! checkpoint covers its member, its lease has expired, and no retained drop
//! manifest pins it, a retry is refused as expired with or without it, so it
//! retires instead of riding every later compaction.
//!
//! Reopen requires every non-terminal member of a durability group to be
//! present, so a group retires whole or not at all. The decision is taken once
//! when the compaction is prepared; record emission and the committed registry
//! both consult that same decision.

use std::collections::BTreeMap;

use super::super::lease::PhysicalNamespaceDurableCheckpointGeneration;
use super::super::registry::{
    PhysicalMutationIdempotencyBindingState, PhysicalMutationIdempotencyRegistry,
    RebuiltPhysicalMutationBindingState,
};
use super::manifest_pin;
use crate::physical_runtime::PhysicalMutationIdempotencyKeyIdentity;

pub(super) struct RecoveredBindingRetirement {
    /// Ascending, because the registry iterates its bindings in key order.
    keys: Vec<(PhysicalMutationIdempotencyKeyIdentity, RecoveredBindingKind)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RecoveredBindingKind {
    Unsealed,
    WalBound,
}

impl RecoveredBindingRetirement {
    pub(super) fn decide(
        registry: &PhysicalMutationIdempotencyRegistry,
        generation: PhysicalNamespaceDurableCheckpointGeneration,
        wal_cutoff_lsn_exclusive: u64,
        retained_drop_materials: &[[u8; 32]],
    ) -> Self {
        let mut groups = BTreeMap::<[u8; 32], bool>::new();
        for state in registry.bindings.values() {
            let (group, retirable) = match state {
                PhysicalMutationIdempotencyBindingState::GroupSealed { group, .. }
                | PhysicalMutationIdempotencyBindingState::RebuiltUnresolved {
                    prior: RebuiltPhysicalMutationBindingState::GroupSealed(group),
                    ..
                } => (*group, false),
                PhysicalMutationIdempotencyBindingState::WalBound {
                    basis,
                    persisted,
                    recovered,
                } => (
                    persisted.group(),
                    *recovered
                        && persisted.member().lsn_range().end_exclusive().get()
                            <= wal_cutoff_lsn_exclusive
                        && basis.key().lease().is_expired_at(generation)
                        && !manifest_pin::pins_terminal_fate(basis, retained_drop_materials),
                ),
                _ => continue,
            };
            *groups.entry(group.group_identity().bytes()).or_insert(true) &= retirable;
        }
        let keys = registry
            .bindings
            .iter()
            .filter_map(|(key, state)| match state {
                PhysicalMutationIdempotencyBindingState::WalBound { persisted, .. }
                    if groups.get(&persisted.group().group_identity().bytes()) == Some(&true) =>
                {
                    Some((*key, RecoveredBindingKind::WalBound))
                }
                // An unsealed binding has no WAL member to cover. Its
                // recovered state comes from the selected checkpoint.
                PhysicalMutationIdempotencyBindingState::RebuiltUnresolved {
                    basis,
                    prior: RebuiltPhysicalMutationBindingState::Unsealed,
                } if basis.key().lease().is_expired_at(generation)
                    && !manifest_pin::pins_terminal_fate(basis, retained_drop_materials) =>
                {
                    Some((*key, RecoveredBindingKind::Unsealed))
                }
                _ => None,
            })
            .collect();
        Self { keys }
    }

    /// A binding terminalized since preparation keeps its terminal fate.
    pub(super) fn retires(
        &self,
        key: &PhysicalMutationIdempotencyKeyIdentity,
        state: &PhysicalMutationIdempotencyBindingState,
    ) -> bool {
        let Ok(index) = self.keys.binary_search_by_key(key, |(key, _)| *key) else {
            return false;
        };
        match state {
            PhysicalMutationIdempotencyBindingState::WalBound {
                recovered: true, ..
            } => self.keys[index].1 == RecoveredBindingKind::WalBound,
            PhysicalMutationIdempotencyBindingState::RebuiltUnresolved {
                prior: RebuiltPhysicalMutationBindingState::Unsealed,
                ..
            } => self.keys[index].1 == RecoveredBindingKind::Unsealed,
            _ => false,
        }
    }
}
