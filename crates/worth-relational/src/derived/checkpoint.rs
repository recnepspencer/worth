//! Derived heads across a checkpoint. Flushing persists each live head's
//! settled parts on their own page, linked from the manifest; a cold page
//! is linked again as it is. After the checkpoint each live graph moves
//! onto the flushed copy of its head's rows, so it pins no resident page,
//! and a reopened home finds every head cold, hydrated on first use.

use worth_id::{BranchId, CommitId, CommitSeq, Stamp};
use worth_signal::Batch;

use super::fault::signal;
use super::heads::{BranchDerived, DerivedHeads};
use super::persist::DerivedParts;
use super::state::DerivedState;
use crate::git::CommitGraph;
use crate::pages::{Incoming, Outgoing, PageCodec, Spilled};
use crate::rows::{RowSpace, REPOINTED};
use crate::Error;

/// One persisted head: its branch, its head commit and its parts' page.
pub(crate) type HeadWire = (u64, ([u8; 32], u8));

/// Persists every head's parts and records where they are.
pub(crate) fn put_heads(
    heads: &DerivedHeads,
    out: &mut Outgoing<'_>,
) -> Result<Vec<HeadWire>, Error> {
    let mut wires = Vec::new();
    for (branch, entry) in heads.entries() {
        let parts = match entry {
            BranchDerived::Live { state, .. } => Spilled::new(state.export()),
            BranchDerived::Cold { parts, .. } => parts.clone(),
        };
        wires.push((branch.get(), (entry.head().to_bytes(), parts.wire(out)?)));
    }
    Ok(wires)
}

/// The heads a manifest recorded, every one cold.
pub(crate) fn take_heads(
    wires: Vec<HeadWire>,
    incoming: &mut Incoming<'_>,
) -> Result<DerivedHeads, Error> {
    let mut entries = Vec::with_capacity(wires.len());
    for (branch, (head, parts)) in wires {
        let parts = Spilled::<DerivedParts>::unwire(parts, incoming)?;
        let head = CommitId::from_bytes(head);
        entries.push((BranchId::new(branch), BranchDerived::Cold { head, parts }));
    }
    Ok(DerivedHeads::from_entries(entries))
}

/// `heads` with every live graph moved onto its head's rows as `graph`
/// (the checkpoint's cold commits) holds them; cold entries stay as they
/// are, now linked from the new manifest.
pub(crate) fn repointed(heads: &DerivedHeads, graph: &CommitGraph) -> Result<DerivedHeads, Error> {
    let mut entries = Vec::new();
    for (branch, entry) in heads.entries() {
        let entry = match entry {
            BranchDerived::Live { head, state } => BranchDerived::Live {
                head: *head,
                state: repoint(state.clone(), &graph.get(*head)?.snapshot.rows)?,
            },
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
