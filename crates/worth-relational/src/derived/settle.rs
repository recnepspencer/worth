//! Settling a transaction's derived outputs on its branch head's long-lived
//! graph, off the writer lock.
//!
//! The head's graph forks in O(1). Phase 0 commits the action's own writes;
//! every node whose recorded reads they touched is marked through the
//! graph's reverse indexes, and only those settle, in parallel waves. Each
//! output that changed is materialized as a row in the next phase, which
//! the graph takes as its next commit, so an output read by another
//! producer — on any entity — re-evaluates exactly its readers, and an
//! output that recomputes equal stops there. A page that fails to load
//! refuses the settlement with the store's own error.

use std::collections::BTreeSet;

use sha2::{Digest, Sha256};
use worth_exec::Work;
use worth_signal::{NodeId, Reading};
use worth_store::BlobStore;
use worth_value::Value;

use super::advance::commit_phase;
use super::fault::signal;
use super::state::{DerivedState, Target};
use crate::commit::{store_blob, Tx};
use crate::constraints::{aspect_key, locate};
use crate::rows::{phase_stamp, Phase, RowChange, AUTHORED};
use crate::schema::DerivedOutput;
use crate::Error;

/// What settling one commit's derived outputs did.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DerivedReport {
    /// Producer evaluations.
    pub evaluated: u64,
    /// Evaluations whose output came out equal, stopping propagation.
    pub cut_off: u64,
    /// Nodes found current by checking their reads, without evaluating.
    pub verified: u64,
    /// Range reads checked by their O(log N) summary.
    pub range_checks: u64,
    /// Phases committed: the action's writes, then each round of outputs.
    pub phases: u64,
}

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
    let clock = tx.reference.clock + 1;
    // One phase per round of outputs; a chain of outputs settles within one
    // round per declaration, so more rounds mean outputs that never settle.
    let last = Phase::try_from(schema.derived().len() + 1).unwrap_or(Phase::MAX - 1);
    let mut report = DerivedReport::default();
    let mut phase = AUTHORED;
    commit_phase(
        &mut state,
        &schema,
        &phase_rows(&base, &changes, clock)?,
        &changes.iter().collect::<Vec<_>>(),
        phase_stamp(clock, phase),
    )?;
    // Every node the graph settles is one this commit fences and reports:
    // those its own writes reach, and those the head already left waiting.
    let mut touched = state.unsettled();
    let mut settled_targets = BTreeSet::new();
    loop {
        report.phases += 1;
        let settled = state.graph.settle_eager(work).map_err(signal)?;
        report.evaluated += settled.evaluated();
        report.cut_off += settled.cut_off();
        report.verified += settled.verified();
        report.range_checks += settled.range_checks();
        fence_reads(tx, &state, &touched)?;
        // Every node this round settled is reconciled with its row, not
        // only those whose output changed: a head a rebased or replayed
        // commit moved holds rows settled on another head, so an output
        // that recomputes equal to the graph's last one can still differ
        // from the row it must show.
        let mut reconciled = touched;
        reconciled.extend_from_slice(settled.changed());
        reconciled.sort_unstable();
        reconciled.dedup();
        let targets: Vec<Target> = reconciled
            .iter()
            .filter_map(|node| state.target_of(*node))
            .collect();
        settled_targets.extend(targets.iter().copied());
        targets.into_iter().for_each(|target| state.touch(target));
        let next = phase + 1;
        tx.rows.enter_phase(next);
        let wrote = materialize(tx, &state, &reconciled, blobs)?;
        tx.rows.enter_phase(AUTHORED);
        if !wrote {
            break;
        }
        if next > last {
            return Err(Error::Producer(
                "derived outputs did not settle within one round per declaration".into(),
            ));
        }
        let changes = tx.rows.changes()?;
        let named: Vec<&RowChange> = changes
            .iter()
            .filter(|change| change.phase == next)
            .collect();
        commit_phase(
            &mut state,
            &schema,
            &phase_rows(&base, &changes, clock)?,
            &named,
            phase_stamp(clock, next),
        )?;
        touched = state.unsettled();
        phase = next;
    }
    Ok(Some((state, report, settled_targets)))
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
/// re-checks them as if the action had read them itself.
fn fence_reads(tx: &mut Tx, state: &DerivedState, touched: &[NodeId]) -> Result<(), Error> {
    for node in touched {
        let Ok(explained) = state.graph.explain(*node) else {
            continue;
        };
        for reading in explained.readings {
            match reading {
                Reading::Row { key, .. } => tx.rows.note_read(&key)?,
                Reading::Range { low, high, .. } => tx.rows.note_range_read(&(low..=high))?,
                Reading::Node { .. } => {}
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
        let aspect = tx.schema.derived()[decl as usize].output;
        let current = tx.rows.get(&aspect_key(placement, entity, aspect))?;
        let fields = match output {
            DerivedOutput::Inline(fields) if current.as_deref() == Some(&fields[..]) => continue,
            DerivedOutput::Inline(fields) => fields,
            DerivedOutput::Blob(bytes) if holds_blob(current.as_deref(), &bytes) => continue,
            DerivedOutput::Blob(bytes) => vec![Value::Blob(store_blob(blobs, &bytes)?)],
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
            blob.length() == bytes.len() as u64
                && blob.content_digest() == <[u8; 32]>::from(Sha256::digest(bytes))
        }
        _ => false,
    }
}
