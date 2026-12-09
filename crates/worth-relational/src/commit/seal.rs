//! Sealing a transaction off the writer lock: required derived outputs are
//! settled (in parallel, in a deterministic order), the laws are checked
//! once more, and the delta, its candidate head and its read sets are
//! frozen into a [`Prepared`] commit the fence admits without re-running
//! the action.

use std::cell::RefCell;
use std::collections::BTreeSet;

use sha2::{Digest, Sha256};
use worth_authz::{BranchAuthorization, RowRef, WriteRequest};
use worth_exec::{CancellationToken, ExecutionBudget, ExecutionRequestPolicy, Work};
use worth_id::{BranchId, CommitId};
use worth_store::BlobStore;
use worth_value::{BlobRef, Value};

use super::record::{Advance, CommitRecord, RootDelta};
use super::tx::Tx;
use crate::constraints::{aspect_key, directory_key, locate, Facts, Placement};
use crate::git::{BranchRef, Snapshot};
use crate::rows::{Cell, Draft, LoggedWrite, ReadSet, Scope, RESERVED_CLUSTERS};
use crate::schema::{DerivedDecl, DerivedOutput};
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
}

/// How a merge or adoption advances the branch, set by the operation that
/// built the transaction.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Advancing {
    pub(crate) advance: Advance,
    pub(crate) merge_source: Option<CommitId>,
}

pub(crate) fn seal(
    mut tx: Tx,
    policy: ExecutionRequestPolicy,
    blobs: &BlobStore,
) -> Result<Prepared, Error> {
    tx.check()?;
    if settle_derived(&mut tx, policy, blobs)? {
        tx.check()?;
    }
    authorize(&mut tx)?;
    let writes = logged(&tx.rows.changes()?);
    let home = logged(&tx.home.changes()?);
    let effects = std::mem::take(&mut tx.effects);
    let commits = !writes.is_empty()
        || tx.advancing.merge_source.is_some()
        || tx.advancing.advance == Advance::GestureAdopt;
    let snapshot = if commits {
        Some(tx.candidate(tx.reference.clock + 1)?)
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
    })
}

/// Admits the actor's direct write to every entity row it changed. The
/// facts are read through the tracked drafts, so a concurrent revocation
/// of what admitted the write refuses it at the fence.
fn authorize(tx: &mut Tx) -> Result<(), Error> {
    let Some(actor) = tx.actor else { return Ok(()) };
    let mut touched = BTreeSet::new();
    for change in tx.rows.changes()? {
        let entity = change.key.entity();
        let directory = match tx.rows.peek(&directory_key(entity))? {
            Some(found) => Some(found),
            None => tx
                .rows
                .base()
                .get(&directory_key(entity))?
                .map(|row| row.cell().clone()),
        };
        if let Some(found) = directory {
            touched.insert(RowRef::new(entity, Placement::decode(&found)?.scope));
        }
    }
    let rows: Vec<RowRef> = touched.into_iter().collect();
    let base = tx.rows.base().clone();
    let (home, branch) = (
        RefCell::new(std::mem::replace(&mut tx.home, Draft::new(base.clone()))),
        RefCell::new(std::mem::replace(&mut tx.rows, Draft::new(base))),
    );
    let facts = Facts::new(&home, &branch);
    let admitted = BranchAuthorization::all_from(tx.schema.policy().clone()).authorize_write(
        &facts,
        &WriteRequest::new(actor, tx.reference.protection(), &rows),
    );
    let loaded = facts.settle();
    (tx.home, tx.rows) = (home.into_inner(), branch.into_inner());
    loaded?;
    admitted.map(|_| ()).map_err(Error::from)
}

fn logged(changes: &[crate::rows::RowChange]) -> Vec<LoggedWrite> {
    changes
        .iter()
        .map(|change| LoggedWrite {
            key: change.key,
            after: change.after.clone(),
        })
        .collect()
}

/// Recomputes every derived output whose inputs this action wrote; answers
/// whether any output was written.
fn settle_derived(
    tx: &mut Tx,
    policy: ExecutionRequestPolicy,
    blobs: &BlobStore,
) -> Result<bool, Error> {
    let decls: Vec<DerivedDecl> = tx.schema.derived().to_vec();
    let work = Work::new(
        policy,
        ExecutionBudget::new(None, None),
        CancellationToken::never(),
    );
    let mut wrote = false;
    for decl in &decls {
        let mut entities = BTreeSet::new();
        for change in tx.rows.changes()? {
            let key = change.key;
            if key.scope() == Scope::Branch
                && key.cluster() < RESERVED_CLUSTERS
                && decl.inputs.contains(&key.aspect())
            {
                entities.insert(key.entity());
            }
        }
        let mut items: Vec<(worth_id::EntityId, Vec<Option<Cell>>)> = Vec::new();
        for entity in entities {
            let Some(placement) = locate(&mut tx.rows, entity)? else {
                continue;
            };
            let inputs = decl
                .inputs
                .iter()
                .map(|aspect| tx.rows.get(&aspect_key(placement, entity, *aspect)))
                .collect::<Result<_, Error>>()?;
            items.push((entity, inputs));
        }
        let outputs = work.map_ordered(&items, |_, (entity, inputs)| {
            let views: Vec<Option<&[Value]>> =
                inputs.iter().map(|input| input.as_deref()).collect();
            (decl.producer)(*entity, &views).map_err(Error::Producer)
        })?;
        for ((entity, _), output) in items.iter().zip(outputs) {
            let fields = match output {
                DerivedOutput::Inline(fields) => fields,
                DerivedOutput::Blob(bytes) => vec![Value::Blob(store_blob(blobs, &bytes)?)],
            };
            tx.put(*entity, decl.output, fields)?;
            wrote = true;
        }
    }
    Ok(wrote)
}

/// Stores `bytes` and answers the reference a row holds for them.
pub(crate) fn store_blob(blobs: &BlobStore, bytes: &[u8]) -> Result<BlobRef, Error> {
    let id = blobs.put(bytes)?;
    let content: [u8; 32] = Sha256::digest(bytes).into();
    Ok(BlobRef::new(content, id.to_bytes(), bytes.len() as u64))
}
