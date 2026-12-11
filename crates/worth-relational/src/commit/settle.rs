//! Settling a transaction's derived outputs on its branch head's long-lived
//! graph, off the writer lock.
//!
//! The head's graph forks in O(1). The authored phase commits the action's
//! own writes; every node whose recorded reads they touched is marked
//! through the graph's reverse indexes, and only those settle, in one
//! eager pass. Each node produces its output's row, so an output read by
//! another producer — on any entity, through any number of links — is read
//! from its node the moment it settles, and an output that recomputes
//! equal stops there. The outputs that changed are then materialized as
//! rows in the one outputs phase, which the graph takes as its next commit
//! without waking anything: every reader of an output reads its producer.
//! A cycle through outputs refuses the commit with nothing written; a page
//! that fails to load refuses it with the store's own error.

use std::collections::BTreeSet;

use sha2::{Digest, Sha256};
use worth_exec::Work;
use worth_id::{u32_to_usize, usize_to_u64};
use worth_signal::{NodeId, Reading};
use worth_store::BlobStore;
use worth_value::Value;

use super::seal::store_blob;
use super::tx::Tx;
use crate::derived::{commit_phase, signal, DerivedReport, DerivedState, Target};
use crate::rows::{aspect_key, locate, phase_stamp, RowChange, AUTHORED, OUTPUTS};
use crate::schema::{DerivedOutput, Schema};
use crate::Error;

/// A transaction's settled head graph, what settling did, and every target
/// it settled.
pub(crate) type Settlement = (DerivedState, DerivedReport, BTreeSet<Target>);

/// The settlement of a transaction's derived outputs; `None` when the
/// schema declares no output or the action wrote nothing.
pub(crate) fn settle_derived(
    tx: &mut Tx,
    work: &Work,
    blobs: &BlobStore,
) -> Result<Option<Settlement>, Error> {
    let schema = tx.schema.clone();
    if schema.derived().is_empty() {
        return Ok(None);
    }
    let changes = tx.rows.changes()?;
    if changes.is_empty() {
        return Ok(None);
    }
    let base = tx.rows.base().clone();
    let mut state = tx
        .base
        .derived
        .state_at(&schema, tx.branch, tx.reference.head, &base)?;
    let clock = tx.commit_clock()?;
    commit_phase(
        &mut state,
        &schema,
        &phase_rows(&base, &changes, clock)?,
        &changes.iter().collect::<Vec<_>>(),
        phase_stamp(clock, AUTHORED),
    )?;
    // Every node the graph settles is one this commit fences and reports:
    // those its own writes reach, and those the head already left waiting.
    let touched = state.unsettled();
    let settled = state
        .graph
        .settle_eager(work)
        .map_err(|error| refusal(&state, &schema, error))?;
    let report = DerivedReport {
        evaluated: settled.evaluated(),
        cut_off: settled.cut_off(),
        verified: settled.verified(),
        range_checks: settled.range_checks(),
        phases: 1,
    };
    fence_reads(tx, &state, &touched)?;
    // Every node settled is reconciled with its row, not only those whose
    // output changed: a head a rebased or replayed commit moved holds rows
    // settled on another head, so an output that recomputes equal to the
    // graph's last one can still differ from the row it must show.
    let mut reconciled = touched;
    reconciled.extend_from_slice(settled.changed());
    reconciled.sort_unstable();
    reconciled.dedup();
    let targets: BTreeSet<Target> = reconciled
        .iter()
        .filter_map(|node| state.target_of(*node))
        .collect();
    targets.iter().for_each(|target| state.touch(*target));
    tx.rows.enter_phase(OUTPUTS);
    let wrote = materialize(tx, &state, &reconciled, blobs);
    tx.rows.enter_phase(AUTHORED);
    if wrote? {
        let changes = tx.rows.changes()?;
        let outputs: Vec<&RowChange> = changes
            .iter()
            .filter(|change| change.phase == OUTPUTS)
            .collect();
        commit_phase(
            &mut state,
            &schema,
            &phase_rows(&base, &changes, clock)?,
            &outputs,
            phase_stamp(clock, OUTPUTS),
        )?;
    }
    Ok(Some((state, report, targets)))
}

/// The graph's refusal of a settlement as this crate's: a cycle names the
/// output that reads itself.
fn refusal(state: &DerivedState, schema: &Schema, error: worth_signal::Error<Error>) -> Error {
    if let worth_signal::Error::Cycle { node } = error
        && let Some((decl, entity)) = state.target_of(node)
        && let Some(declared) = schema.derived().get(u32_to_usize(decl))
    {
        return Error::DerivedCycle {
            entity,
            output: declared.output,
        };
    }
    signal(error)
}

/// The base rows with `changes` applied, each at its own phase.
fn phase_rows(
    base: &crate::rows::RowSpace,
    changes: &[RowChange],
    clock: u64,
) -> Result<crate::rows::RowSpace, Error> {
    let mut rows = base.clone();
    rows.apply_phased(changes, clock)?;
    Ok(rows)
}

/// Records every read the `touched` nodes rest on in the transaction's
/// read set, empty results and absent rows included, so the writer fence
/// re-checks them as if the action had read them itself. A read of another
/// output is a read of that output's row.
fn fence_reads(tx: &mut Tx, state: &DerivedState, touched: &[NodeId]) -> Result<(), Error> {
    for node in touched {
        let Ok(explained) = state.graph.explain(*node) else {
            continue;
        };
        for reading in explained.readings {
            match reading {
                Reading::Row { key, .. } => tx.rows.note_read(&key)?,
                Reading::Range { low, high, .. } => tx.rows.note_range_read(&(low..=high))?,
                Reading::Node { node, .. } => {
                    if let Some(row) = state.output_of(node) {
                        tx.rows.note_read(&row)?;
                    }
                }
            }
        }
    }
    Ok(())
}

/// Writes each settled output that differs from its row; answers whether
/// any was written. A producer refusal refuses the commit.
fn materialize(
    tx: &mut Tx,
    state: &DerivedState,
    settled: &[NodeId],
    blobs: &BlobStore,
) -> Result<bool, Error> {
    let mut wrote = false;
    for node in settled {
        let Some((decl, entity)) = state.target_of(*node) else {
            continue;
        };
        let produced = state
            .graph
            .peek(*node)
            .map_err(signal)?
            .cloned()
            .ok_or(Error::Producer("a settled output is missing".into()))?;
        let output = produced.map_err(Error::Producer)?;
        let Some(placement) = locate(&mut tx.rows, entity)? else {
            continue;
        };
        let aspect = tx
            .schema
            .derived()
            .get(u32_to_usize(decl))
            .ok_or(Error::Schema("a derived target names no declaration"))?
            .output;
        let current = tx.rows.get(&aspect_key(placement, entity, aspect))?;
        let fields = match output {
            DerivedOutput::Inline(fields) if current.as_deref() == Some(&fields[..]) => continue,
            DerivedOutput::Inline(fields) => fields,
            DerivedOutput::Blob(bytes) if holds_blob(current.as_deref(), &bytes) => continue,
            DerivedOutput::Blob(bytes) => vec![Value::blob(store_blob(blobs, &bytes)?)],
        };
        tx.put(entity, aspect, fields)?;
        wrote = true;
    }
    Ok(wrote)
}

/// Whether `fields` already reference exactly `bytes`.
fn holds_blob(fields: Option<&[Value]>, bytes: &[u8]) -> bool {
    match fields {
        Some([Value::Blob(blob)]) => {
            blob.length() == usize_to_u64(bytes.len())
                && blob.content_digest() == <[u8; 32]>::from(Sha256::digest(bytes))
        }
        _ => false,
    }
}
