//! Derived heads across a checkpoint. Flushing persists each head's
//! settled parts as a paged tree keyed by target, linked from the manifest:
//! a live head rewrites only the targets that changed since the tree it
//! stands on, so unchanged targets and forks of one head share cold pages,
//! and a cold head's tree is linked again as it is. After the checkpoint
//! each live graph moves onto the flushed copy of its head's rows and
//! stands on the tree just persisted, so it pins no resident page; a
//! reopened home finds every head cold. Unaffected commits and moves keep
//! it cold until an operation needs its graph.

use worth_id::{BranchId, CommitId, CommitSeq, Stamp};
use worth_ptree::{HeapNodeStore, PTree};
use worth_signal::Batch;

use super::fault::signal;
use super::footprint::Footprint;
use super::heads::{BranchDerived, DerivedHeads};
use super::parts::ColdParts;
use super::state::DerivedState;
use crate::pages::{put_tree, take_tree, Incoming, Outgoing, PageCodec, TreeWire};
use crate::rows::{RowSpace, REPOINTED};
use crate::Error;

/// One persisted head: its branch, its head commit, and its parts' graph
/// revision, deferred status and tree (including its root footprint).
pub(crate) type HeadWire = (
    u64,
    (
        [u8; 32],
        ((Stamp, bool), TreeWire<<Footprint as PageCodec>::Wire>),
    ),
);

/// Persists every head's parts and records where they are.
pub(crate) fn put_heads(
    heads: &DerivedHeads,
    out: &mut Outgoing<'_>,
) -> Result<Vec<HeadWire>, Error> {
    let mut wires = Vec::new();
    for (branch, entry) in heads.entries() {
        let parts = match entry {
            BranchDerived::Live { state, .. } => state.persisted(out.pages())?,
            BranchDerived::Cold { parts, .. } => parts.clone(),
        };
        let tree = put_tree(&parts.tree, out)?;
        wires.push((
            branch.get(),
            (
                entry.head().to_bytes(),
                ((parts.revision, parts.deferred), tree),
            ),
        ));
    }
    Ok(wires)
}

/// The heads a manifest recorded, every one cold.
pub(crate) fn take_heads(
    wires: Vec<HeadWire>,
    incoming: &mut Incoming<'_>,
) -> Result<DerivedHeads, Error> {
    let mut entries = Vec::with_capacity(wires.len());
    let mut previous = None;
    for (branch, (head, ((revision, deferred), tree))) in wires {
        if previous.replace(branch).is_some_and(|last| last >= branch) {
            return Err(Error::Corrupt("derived head order"));
        }
        let parts = ColdParts {
            revision,
            deferred,
            tree: take_tree(tree, incoming)?,
        };
        let head = CommitId::from_bytes(head);
        entries.push((BranchId::new(branch), BranchDerived::Cold { head, parts }));
    }
    Ok(DerivedHeads::from_entries(entries))
}

/// `heads` with every live graph moved onto its head's rows as `rows_of`
/// (the checkpoint's cold commits) answers them, standing on the parts tree
/// `flushed` (the heads the checkpoint persisted) records for it; cold
/// entries stay as they are, now linked from the new manifest.
pub(crate) fn repointed(
    heads: &DerivedHeads,
    rows_of: impl Fn(CommitId) -> Result<RowSpace, Error>,
    flushed: &DerivedHeads,
) -> Result<DerivedHeads, Error> {
    let mut entries = Vec::new();
    for (branch, entry) in heads.entries() {
        let entry = match entry {
            BranchDerived::Live { head, state } => {
                let mut state = repoint(state.clone(), &rows_of(*head)?)?;
                if let Some(BranchDerived::Cold { parts, .. }) = flushed.entry(*branch) {
                    let base = (parts.tree.clone(), PTree::new(HeapNodeStore::new()));
                    state.stand_on(Some(base), Vec::new());
                }
                BranchDerived::Live { head: *head, state }
            }
            cold @ BranchDerived::Cold { .. } => cold.clone(),
        };
        entries.push((*branch, entry));
    }
    Ok(DerivedHeads::from_entries(entries))
}

/// `state` reading `rows`, the same rows on flushed pages, as one commit
/// after every phase of its last and before the next one's first. A graph
/// already moved since its last commit reads them already.
fn repoint(mut state: DerivedState, rows: &RowSpace) -> Result<DerivedState, Error> {
    let revision = state.revision();
    let stamp = Stamp::new(
        revision.epoch(),
        CommitSeq::new(revision.seq().get() | u64::from(REPOINTED)),
    );
    if stamp == revision {
        return Ok(state);
    }
    let mut batch = Batch::new();
    batch.rows(state.source, rows.tree().clone(), []);
    state.graph.commit(stamp, batch).map_err(signal)?;
    Ok(state)
}
