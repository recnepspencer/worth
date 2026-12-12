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

/// Refuses effects declared where they could be lost or outlive what
/// declared them: a memory-only branch or an open gesture. A gesture's
/// effects are declared once it is adopted. Only an auditing operation
/// may record to the audit destination.
pub(super) fn check_effect_posture(tx: &Tx) -> Result<(), Error> {
    if !tx.reference.is_live() {
        // The keyed owner hashes the branch into the receipt key. Review
        // and lifecycle writes go through their own movement doors.
        use crate::rows::SystemCluster;
        if tx
            .home
            .written()
            .iter()
            .any(|k| !super::tx_home::local_write(*k, tx.branch))
            || (tx.advancing.merge_source.is_none()
                && tx.kind != crate::git::CommitKind::CherryPick
                && tx
                    .rows
                    .written()
                    .iter()
                    .any(|k| k.cluster() == SystemCluster::Schedules.id()))
        {
            return Err(Error::EffectPosture { branch: tx.branch });
        }
    }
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
pub(crate) fn check_preview_changes(
    branch: worth_id::BranchId,
    changes: &[crate::rows::RowChange],
    production: Option<&crate::rows::RowSpace>,
) -> Result<(), Error> {
    use worth_value::Value;
    let secrets = |fields: &[Value], other: &[Value]| {
        let secret = |(_, v): &(usize, &Value)| matches!(v, Value::Secret(_));
        fields
            .iter()
            .enumerate()
            .filter(secret)
            .eq(other.iter().enumerate().filter(secret))
    };
    for change in changes {
        let before = change.before.as_ref().map(|a| a.cell().as_ref());
        let after = change.after.as_deref();
        let schedule = change.key.cluster() == crate::rows::SystemCluster::Schedules.id();
        if before == after
            || (!schedule && secrets(before.unwrap_or_default(), after.unwrap_or_default()))
        {
            continue;
        }
        if let Some(source) = production {
            let row = source.get(&change.key)?;
            let admitted = row.as_ref().map(|a| a.cell().as_ref());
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
    let production = if source == Some(super::MAIN) {
        commit
            .merge_source()
            .map(|id| base.commit(id))
            .transpose()?
    } else if commit.kind == crate::git::CommitKind::CherryPick
        && let Some(id) = commit.source
    {
        Some(base.commit(id)?).filter(|node| node.branch == super::MAIN)
    } else {
        None
    };
    check_preview_changes(
        commit.branch,
        changes,
        production.as_ref().map(|node| &node.snapshot.rows),
    )
}
