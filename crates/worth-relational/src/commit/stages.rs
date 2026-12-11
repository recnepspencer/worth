//! The commit pipeline's stages, in the one order every commit runs them.

use std::collections::BTreeSet;

use worth_id::ScopeKey;

use super::tx::Tx;
use crate::effects::{EffectIntent, AUDIT_DESTINATION};
use crate::git::DurabilityPolicy;
use crate::rows::{directory_key, DirectoryRow, RowKey, Scope, SystemCluster};
use crate::Error;

/// One stage of a commit, in pipeline order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum CommitStage {
    /// The action's edits stand; its preconditions and effect posture are
    /// checked against the head it read.
    ApplyEdits,
    /// Derived outputs settle on the candidate head and its indexes take
    /// the new keys.
    UpdateIndirectIndexKeysAndDerivedViews,
    /// Partitions the action never opened but whose rows its writes reach
    /// through relations are found, every adjacency read recorded.
    DiscoverUnopenedAffectedScopes,
    /// Laws, invariants and the actor's write rights are checked.
    RunConstraintsAndInvariants,
    /// Outputs the checks' own writes require settle.
    SettleRemainingRequiredOutputs,
    /// The fence admits the sealed commit and swaps the root.
    CompareAndSwapRoot,
}

/// Refuses effects declared where they could be lost or outlive what
/// declared them: a memory-only branch or an open gesture. A gesture's
/// effects are declared once it is adopted. Only an auditing operation
/// may record to the audit destination.
pub(super) fn check_effect_posture(tx: &Tx) -> Result<(), Error> {
    if tx.effects.is_empty() {
        return Ok(());
    }
    let forged = |intent: &EffectIntent| intent.destination == AUDIT_DESTINATION;
    if !tx.audits && tx.effects.iter().any(forged) {
        return Err(Error::BreakGlass("the audit destination is reserved"));
    }
    let reference = &tx.reference;
    if reference.gesture_of.is_some() || reference.durability == DurabilityPolicy::MemoryOnly {
        return Err(Error::EffectPosture {
            branch: reference.id,
        });
    }
    Ok(())
}

/// The partitions of every entity related to an entity the action
/// changed, other than those the changes themselves are in. Each
/// adjacency is read through the action's tracked rows, so an edge that a
/// racing commit adds — even to an entity with none — refuses this one.
pub(super) fn discover_affected_scopes(tx: &mut Tx) -> Result<BTreeSet<ScopeKey>, Error> {
    let changes = tx.rows.changes()?;
    let mut opened = BTreeSet::new();
    let mut entities = BTreeSet::new();
    for change in &changes {
        if change.key.scope() != Scope::Branch
            || change.key.cluster() == SystemCluster::Directory.id()
        {
            continue;
        }
        entities.insert(change.key.entity());
    }
    let mut related = BTreeSet::new();
    for entity in &entities {
        if let Some(cell) = tx.rows.get(&directory_key(*entity))? {
            opened.insert(DirectoryRow::decode(&cell)?.scope);
        }
        for range in [
            RowKey::entity_range(Scope::Branch, SystemCluster::RelationOut.id(), *entity),
            RowKey::entity_range(Scope::Branch, SystemCluster::RelationIn.id(), *entity),
        ] {
            tx.rows.scan(&range, |key, _| {
                related.insert(key.item());
            })?;
        }
    }
    let mut scopes = BTreeSet::new();
    for entity in related {
        if let Some(cell) = tx.rows.get(&directory_key(entity))? {
            scopes.insert(DirectoryRow::decode(&cell)?.scope);
        }
    }
    Ok(scopes.difference(&opened).copied().collect())
}
