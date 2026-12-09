//! Sealing a transaction off the writer lock: required derived outputs are
//! settled on the branch head's long-lived signal graph (in parallel, in a
//! deterministic order), the laws are checked once more, and the delta,
//! its candidate head (with the settled graph) and its read sets are
//! frozen into a [`Prepared`] commit the fence admits without re-running
//! the action.

use std::collections::BTreeSet;

use sha2::{Digest, Sha256};
use worth_authz::{BranchAuthorization, RowRef, WriteRequest};
use worth_exec::{CancellationToken, ExecutionRequestPolicy, Work};
use worth_id::{BranchId, CommitId};
use worth_store::BlobStore;
use worth_value::BlobRef;

use super::probes::SpatialProbe;
use super::record::{Advance, CommitRecord, RootDelta};
use super::stages::{check_effect_posture, discover_affected_scopes, CommitStage};
use super::tx::Tx;
use crate::constraints::{directory_key, Placement};
use crate::derived::{settle_derived, DerivedReport, Target};
use crate::git::{BranchRef, Snapshot};
use crate::naming::settle_postures;
use crate::rows::{LoggedWrite, ReadSet};
use crate::schema::Schema;
use crate::Error;

/// A sealed commit waiting for the fence.
pub(crate) struct Prepared {
    pub(crate) branch: BranchId,
    pub(crate) seen: BranchRef,
    /// `None` when the action changed nothing.
    pub(crate) delta: Option<RootDelta>,
    /// The candidate head, valid while the branch has not moved.
    pub(crate) snapshot: Option<Snapshot>,
    pub(crate) reads: ReadSet,
    pub(crate) home_reads: ReadSet,
    /// For a gesture adoption: the gesture and the head it adopted.
    pub(crate) adopts: Option<(BranchId, CommitId)>,
    /// What settling derived outputs did.
    pub(crate) derived: DerivedReport,
    /// The stages sealing ran, in order.
    pub(crate) stages: Vec<CommitStage>,
    /// Partitions the action's writes reach that it never opened.
    pub(crate) affected: usize,
    /// Spatial queries the action ran, and the schema to re-run them under.
    pub(crate) probes: (Vec<SpatialProbe>, Schema),
    /// Every derived target the action settled on the head it began on.
    pub(crate) settled: BTreeSet<Target>,
}

/// How a merge or adoption advances the branch, set by the operation that
/// built the transaction.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Advancing {
    pub(crate) advance: Advance,
    pub(crate) merge_source: Option<CommitId>,
    /// For a gesture adoption: the gesture and the head it adopts, which
    /// the fence requires to be still open and unmoved.
    pub(crate) adopts: Option<(BranchId, CommitId)>,
}

pub(crate) fn seal(
    mut tx: Tx,
    policy: ExecutionRequestPolicy,
    blobs: &BlobStore,
) -> Result<Prepared, Error> {
    let work = Work::new(policy, tx.budget, CancellationToken::never());
    let mut stages = vec![CommitStage::ApplyEdits];
    tx.check_expectations()?;
    check_effect_posture(&tx)?;
    stages.push(CommitStage::UpdateIndirectIndexKeysAndDerivedViews);
    let mut settled = settle_derived(&mut tx, &work, blobs)?;
    stages.push(CommitStage::DiscoverUnopenedAffectedScopes);
    let affected = discover_affected_scopes(&mut tx)?;
    stages.push(CommitStage::RunConstraintsAndInvariants);
    let edited = tx.rows.changes()?;
    tx.check()?;
    settle_postures(&tx.postures, &mut tx.rows)?;
    authorize(&mut tx)?;
    stages.push(CommitStage::SettleRemainingRequiredOutputs);
    if tx.rows.changes()? != edited {
        settled = settle_derived(&mut tx, &work, blobs)?.or(settled);
        tx.check()?;
    }
    let (state, report, settled) = match settled {
        Some((state, report, targets)) => (Some(state), report, targets),
        None => (None, DerivedReport::default(), BTreeSet::new()),
    };
    let writes = logged(&tx.rows.changes()?);
    let home = logged(&tx.home.changes()?);
    let effects = std::mem::take(&mut tx.effects);
    let commits = !writes.is_empty()
        || tx.advancing.merge_source.is_some()
        || tx.advancing.advance == Advance::GestureAdopt;
    let snapshot = if commits {
        let mut snapshot = tx.candidate(tx.reference.clock + 1)?;
        snapshot.derived = state;
        Some(snapshot)
    } else {
        None
    };
    let delta = if commits {
        Some(RootDelta::Commit(CommitRecord {
            branch: tx.branch,
            kind: tx.kind,
            advance: tx.advancing.advance,
            merge_source: tx.advancing.merge_source,
            undo_group: tx.undo_group,
            writes,
            home,
            effects,
        }))
    } else if !home.is_empty() || !effects.is_empty() {
        Some(RootDelta::Home {
            writes: home,
            effects,
        })
    } else {
        None
    };
    Ok(Prepared {
        branch: tx.branch,
        seen: tx.reference,
        delta,
        snapshot,
        reads: tx.rows.reads().clone(),
        home_reads: tx.home.reads().clone(),
        adopts: tx.advancing.adopts,
        derived: report,
        stages,
        affected: affected.len(),
        probes: (tx.probes.take(), tx.schema.clone()),
        settled,
    })
}

/// Admits the actor's direct write to every entity row it changed. The
/// facts are read through the tracked drafts, so a concurrent revocation
/// of what admitted the write refuses it at the fence.
fn authorize(tx: &mut Tx) -> Result<(), Error> {
    let Some(actor) = tx.actor else { return Ok(()) };
    // Every attempted write is judged, not only the effective changes: a
    // write of a row's own value must refuse exactly as any other write
    // would, or its silent success would confirm a guessed value.
    let mut touched = BTreeSet::new();
    for key in tx.rows.written() {
        let entity = key.entity();
        let key = directory_key(entity);
        // An entity moved across partitions needs the write right in the
        // one it leaves and the one it enters.
        let committed = tx.rows.base().get(&key)?.map(|row| row.cell().clone());
        for found in [committed, tx.rows.peek(&key)?].into_iter().flatten() {
            touched.insert(RowRef::new(entity, Placement::decode(&found)?.scope));
        }
    }
    let rows: Vec<RowRef> = touched.into_iter().collect();
    let (policy, branch, sharing) = (tx.schema.policy().clone(), tx.branch, tx.reference.sharing);
    tx.with_facts(|facts| {
        let protection = facts.protection(branch, sharing);
        BranchAuthorization::all_from(policy)
            .authorize_write(facts, &WriteRequest::new(actor, protection, &rows))
            .map(|_| ())
    })?
    .map_err(Error::from)
}

fn logged(changes: &[crate::rows::RowChange]) -> Vec<LoggedWrite> {
    changes
        .iter()
        .map(|change| LoggedWrite {
            key: change.key,
            after: change.after.clone(),
            phase: change.phase,
        })
        .collect()
}

/// Stores `bytes` and answers the reference a row holds for them.
pub(crate) fn store_blob(blobs: &BlobStore, bytes: &[u8]) -> Result<BlobRef, Error> {
    let id = blobs.put(bytes)?;
    let content: [u8; 32] = Sha256::digest(bytes).into();
    Ok(BlobRef::new(content, id.to_bytes(), bytes.len() as u64))
}
