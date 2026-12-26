//! The commit pipeline's stages, in the one order every commit runs them.

use std::collections::BTreeSet;

use worth_id::ScopeKey;

use super::tx::Tx;
use crate::effects::{EffectIntent, AUDIT_DESTINATION};
use crate::git::DurabilityPolicy;
use crate::rows::{all_edges, directory_key, DirectoryRow, Scope};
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

pub(super) fn durable_outside_gesture(reference: &crate::BranchRef) -> bool {
    reference.durability == DurabilityPolicy::PowerLossDurable && reference.gesture_of.is_none()
}

/// Refuses effects declared where they could be lost or outlive what
/// declared them: a memory-only branch or an open gesture. A gesture's
/// effects are declared once it is adopted. Only an auditing operation
/// may record to the audit destination.
pub(super) fn check_effect_posture(tx: &Tx) -> Result<(), Error> {
    let durable = durable_outside_gesture(&tx.reference);
    let refused = || Error::EffectPosture { branch: tx.branch };
    if !tx.reference.is_live() {
        // Single-use proofs and plan digests outlive the branch. Only a
        // durable commit outside a gesture may consume them.
        for (key, _) in tx.home.attempts() {
            if !super::tx_home::local_write(tx, key, durable)? {
                return Err(refused());
            }
        }
        if tx.advancing.merge_source.is_none()
            && tx.kind != crate::git::CommitKind::CherryPick
            && tx
                .rows
                .attempts()
                .any(|(key, _)| key.cluster() == crate::rows::SystemCluster::Schedules.id())
        {
            return Err(refused());
        }
    }
    if tx.effects.is_empty() {
        return Ok(());
    }
    let forged = |intent: &EffectIntent| intent.destination == AUDIT_DESTINATION;
    if !tx.audits && tx.effects.iter().any(forged) {
        return Err(Error::BreakGlass("the audit destination is reserved"));
    }
    if !durable {
        return Err(refused());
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
        if change.key.scope() != Scope::Branch {
            continue;
        }
        entities.insert(change.key.entity());
    }
    let mut related = BTreeSet::new();
    for entity in &entities {
        if let Some(cell) = tx.rows.get(&directory_key(*entity))? {
            opened.insert(DirectoryRow::decode(&cell)?.scope);
        }
        for range in all_edges(*entity) {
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

/// Only unchanged protected values from the admitted production snapshot
/// may cross into an inert branch. A pick has one parent, so record its
/// source separately even for trusted replays without an actor account.
pub fn check_preview_changes(
    branch: worth_id::BranchId,
    changes: &[crate::rows::RowChange],
    production: Option<&crate::rows::RowSpace>,
) -> Result<(), Error> {
    use crate::rows::{Atom, StoredCell, StoredValue};
    use worth_value::Value;
    let secrets = |fields: Option<&StoredCell>| {
        let secret = |(_, v): &(usize, StoredValue)| matches!(v.inline(), Some(Value::Secret(_)));
        let slots = fields.into_iter().flat_map(StoredCell::slots);
        slots.enumerate().filter(secret).collect::<Vec<_>>()
    };
    for change in changes {
        let before = change.before.as_ref().map(Atom::cell);
        let after = change.after.as_ref();
        let schedule = change.key.cluster() == crate::rows::SystemCluster::Schedules.id();
        if before == after || (!schedule && secrets(before) == secrets(after)) {
            continue;
        }
        if let Some(source) = production {
            let row = source.get(&change.key)?;
            let admitted = row.as_ref().map(Atom::cell);
            if admitted == after {
                continue;
            }
        }
        return Err(Error::EffectPosture { branch });
    }
    Ok(())
}

pub(super) fn check_transfer(
    base: &super::DbRoot,
    commit: &super::record::CommitRecord,
    source: Option<worth_id::BranchId>,
    changes: &[crate::rows::RowChange],
) -> Result<(), Error> {
    // A live merge is governed by its source branch. A preview can
    // share a MAIN head without gaining permission to export secrets.
    // Replays have no live source, so check the recorded input's origin.
    let recorded = if commit.kind == crate::git::CommitKind::CherryPick {
        commit.source
    } else {
        commit.merge_source()
    };
    let production = recorded
        .map(|id| base.commit(id))
        .transpose()?
        .filter(|node| source.unwrap_or(node.branch) == super::MAIN);
    check_preview_changes(
        commit.branch,
        changes,
        production.as_ref().map(|node| &node.snapshot.rows),
    )
}

/// A merge has already cleared the admitting branch (or the recorded
/// origin for reapplication) during sealing. A MAIN head may itself be a
/// fast-forward to a preview commit. Check the exact second-parent rows
/// again without trying to infer the admitting ref from the node author.
pub(super) fn check_sealed_transfer(
    base: &super::DbRoot,
    commit: &super::record::CommitRecord,
    changes: &[crate::rows::RowChange],
) -> Result<(), Error> {
    if commit.advance == super::record::Advance::Merge {
        let parent = commit
            .merge_source()
            .map(|id| base.commit(id))
            .transpose()?;
        check_preview_changes(
            commit.branch,
            changes,
            parent.as_ref().map(|n| &n.snapshot.rows),
        )
    } else {
        check_transfer(base, commit, None, changes)
    }
}
