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
//! A reader a reopen deferred, because a page it read could not be loaded,
//! settles in a further pass of the same commit when an output it read
//! changed, before anything is materialized.
//! A cycle through outputs refuses the commit with nothing written; a page
//! that fails to load refuses it with the store's own error.

use std::collections::BTreeSet;

use sha2::{Digest, Sha256};
use worth_exec::{CancellationToken, ExecutionRequestPolicy, Work};
use worth_id::{u32_to_usize, usize_to_u64, EntityId, SchemaAspectId};
use worth_signal::{NodeId, SettledRead};
use worth_store::BlobStore;
use worth_value::{BlobRef, Value};

use super::seal::store_blob;
use super::tx::Tx;
use crate::constraints::{check_shape, move_claims, Held, Observation};
use crate::derived::{blob_ref, commit_phase, signal, DerivedReport, DerivedState, Target};
use crate::rows::{
    aspect_key, locate, phase_stamp, Cell, RowChange, RowKey, Scope, AUTHORED, OUTPUTS,
};
use crate::schema::{DerivedOutput, ProducerFailure, Schema};
use crate::Error;

/// A transaction's settled head graph, what settling did, and every target
/// it settled.
pub(super) struct Settlement {
    pub(super) state: DerivedState,
    pub(super) report: DerivedReport,
    pub(super) targets: BTreeSet<Target>,
    pub(super) materialized: (Vec<RowChange>, crate::rows::RowSpace),
}

/// The settlement of a transaction's derived outputs; `None` when the
/// schema declares no output, the action wrote nothing or the cold
/// head proves its outputs still hold. `blobs` is
/// `None` for a merge preview, which stores nothing.
pub(super) fn settle_derived(
    tx: &mut Tx,
    work: &Work,
    blobs: Option<&BlobStore>,
) -> Result<Option<Settlement>, Error> {
    let schema = tx.schema.clone();
    if schema.derived().is_empty() {
        return Ok(None);
    }
    let changes = tx.rows.changes()?;
    if changes.is_empty()
        || tx
            .base
            .derived
            .stays_cold(&schema, tx.branch, tx.reference.head, &changes)?
    {
        return Ok(None);
    }
    let base = tx.rows.base().clone();
    let mut state = tx
        .base
        .derived
        .state_at(&schema, tx.branch, tx.reference.head, &base)?;
    let clock = tx.commit_clock()?;
    let authored = phase_rows(&base, &changes, clock)?;
    let previewer = tx.previewer.clone();
    let observes = |entity, field| match &previewer {
        Some(sees) => sees(entity, Observation::Field(field)),
        None => Ok(true),
    };
    commit_phase(
        &mut state,
        &schema,
        &authored,
        &changes.iter().collect::<Vec<_>>(),
        phase_stamp(clock, AUTHORED),
        &observes,
    )?;
    let (touched, changed, report) =
        settle_passes(&mut state, &schema, &authored, work, &observes)?;
    fence_reads(tx, &state, &touched)?;
    // Every node settled is reconciled with its row, not only those whose
    // output changed: a head a rebased or replayed commit moved holds rows
    // settled on another head, so an output that recomputes equal to the
    // graph's last one can still differ from the row it must show.
    let mut reconciled = touched;
    reconciled.extend_from_slice(&changed);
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
    let materialized = if wrote? {
        let changes = tx.rows.changes()?;
        let rows = phase_rows(&base, &changes, clock)?;
        let outputs: Vec<&RowChange> = changes
            .iter()
            .filter(|change| change.phase == OUTPUTS)
            .collect();
        commit_phase(
            &mut state,
            &schema,
            &rows,
            &outputs,
            phase_stamp(clock, OUTPUTS),
            &observes,
        )?;
        (changes, rows)
    } else {
        (changes, authored)
    };
    Ok(Some(Settlement {
        state,
        report,
        targets,
        materialized,
    }))
}

/// Settles `tx`'s derived outputs exactly as its seal will, storing no
/// blob: a merge preview judges the outputs its merge commit would land,
/// and the unique claims they move.
pub(crate) fn settle_unsealed(tx: &mut Tx, workers: ExecutionRequestPolicy) -> Result<(), Error> {
    let work = Work::new(workers, tx.budget, CancellationToken::never());
    settle_derived(tx, &work, None).map(drop)
}

/// Settles every node waiting on the head, in one pass unless a reader the
/// reopen deferred reads an output that pass produced: each such reader is
/// declared over `authored`, the rows as the action left them, and
/// settles in a further pass, before any output is materialized. Answers
/// every node settled, those whose output changed, and the counts.
fn settle_passes(
    state: &mut DerivedState,
    schema: &Schema,
    authored: &crate::rows::RowSpace,
    work: &Work,
    observes: &dyn Fn(EntityId, SchemaAspectId) -> Result<bool, Error>,
) -> Result<(Vec<NodeId>, Vec<NodeId>, DerivedReport), Error> {
    let (mut touched, mut changed) = (Vec::new(), Vec::new());
    let mut report = DerivedReport::default();
    loop {
        let unsettled = state.unsettled();
        let settled = state
            .graph
            .settle_eager(work)
            .map_err(|error| refusal(state, schema, error))?;
        report.evaluated += settled.evaluated();
        report.cut_off += settled.cut_off();
        report.verified += settled.verified();
        report.range_checks += settled.range_checks();
        report.phases += 1;
        let woken = state.wake_readers_of(unsettled.iter().chain(settled.changed()).copied());
        touched.extend(unsettled);
        changed.extend_from_slice(settled.changed());
        if woken.is_empty() {
            return Ok((touched, changed, report));
        }
        for target in woken {
            state.declare_for_phase(schema, authored, target, observes)?;
        }
    }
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
    // Consecutive formula evaluations often read the same owner and
    // field at the same positions. Only skip a key already fenced here.
    let mut fenced = [None; 8];
    let mut fence = tx.rows.settlement_reads();
    for node in touched {
        let reads = state.graph.recorded_reads(*node).map_err(signal)?;
        for (at, reading) in reads.enumerate() {
            let key = match reading {
                SettledRead::Row { key, .. } => key,
                SettledRead::Node { node, .. } => {
                    let Some(key) = state.output_of(node) else {
                        continue;
                    };
                    key
                }
                SettledRead::Range { low, high, .. } => {
                    // Rank postings live only in the graph source. Fence the
                    // owner's authored cluster against concurrent gap inserts.
                    if low.scope() == Scope::Volatile {
                        let range = RowKey::cluster_range(Scope::Branch, low.cluster());
                        fence.range(*range.start(), *range.end())?;
                    } else {
                        fence.range(low, high)?;
                    }
                    continue;
                }
            };
            // A posting is reached through its fenced prefix.
            if key.scope() == Scope::Volatile {
                continue;
            }
            if let Some(prior) = fenced.get_mut(at)
                && prior.replace(key) == Some(key)
            {
                continue;
            }
            fence.point(key)?;
        }
    }
    Ok(())
}

/// Writes each settled output that differs from its row, or removes the
/// row of an output that produces none; answers whether any changed. The
/// unique claims the outputs move are moved together, every release before
/// any claim ([`move_claims`]), so outputs exchanging values in one commit
/// never collide. A producer refusal refuses the commit (a preview, only
/// where its reader observes the output). `blobs` is `None`
/// for a preview, which stores nothing: a blob output names the reference
/// the store would answer.
fn materialize(
    tx: &mut Tx,
    state: &DerivedState,
    settled: &[NodeId],
    blobs: Option<&BlobStore>,
) -> Result<bool, Error> {
    let (mut released, mut taken): (Vec<Held>, Vec<Held>) = (Vec::new(), Vec::new());
    let mut rows = Vec::with_capacity(settled.len());
    for node in settled {
        let Some((decl, entity)) = state.target_of(*node) else {
            continue;
        };
        let produced = state
            .graph
            .peek(*node)
            .map_err(signal)?
            .ok_or_else(|| Error::Producer("a settled output is missing".into()))?;
        let aspect = tx
            .schema
            .derived()
            .get(u32_to_usize(decl))
            .ok_or(Error::Schema("a derived target names no declaration"))?
            .output;
        let output = match (produced, &tx.previewer) {
            (Ok(output), _) => output,
            // A refusal a previewing reader may not observe never decides
            // its preview: the output is left as it stands.
            (Err(_), Some(observes)) if !observes(entity, Observation::Field(aspect))? => continue,
            (Err(ProducerFailure::Store(fault)), _) => return Err(Error::Store((**fault).clone())),
            (Err(ProducerFailure::Refused(reason)), _) => {
                return Err(Error::Producer(reason.clone()))
            }
        };
        // A rank posting belongs only to the graph's produced-key index.
        if state
            .output_of(*node)
            .is_some_and(|key| key.scope() == Scope::Volatile)
        {
            continue;
        }
        let Some(placement) = locate(&mut tx.rows, entity)? else {
            continue;
        };
        let key = aspect_key(placement, entity, aspect);
        let current = tx.rows.get(&key)?;
        let after = match output {
            DerivedOutput::Inline(fields) if current.as_deref() == Some(fields.as_slice()) => {
                continue
            }
            DerivedOutput::Inline(fields) => Some(Cell::from(fields.as_slice())),
            DerivedOutput::Blob(bytes) if holds_blob(current.as_deref(), bytes) => continue,
            DerivedOutput::Blob(bytes) => Some(Cell::from([Value::blob(stored(
                blobs,
                bytes,
                &mut tx.blobs.outputs,
            )?)])),
            DerivedOutput::Absent if current.is_none() => continue,
            DerivedOutput::Absent => None,
        };
        if let Some(fields) = &after {
            check_shape(&tx.schema, entity, aspect, fields)?;
        }
        tx.note_endpoints(aspect);
        if !tx.schema.unique().is_empty() {
            released.push((entity, placement, aspect, current));
            taken.push((entity, placement, aspect, after.clone()));
        }
        rows.push((key, after));
    }
    let observes = tx.previewer.as_ref();
    move_claims(&tx.schema, &mut tx.rows, (&released, &taken), observes)?;
    let wrote = !rows.is_empty();
    for (key, after) in rows {
        match after {
            Some(after) => tx.rows.put(key, after)?,
            None => tx.rows.delete(key)?,
        }
    }
    Ok(wrote)
}

/// The reference `bytes` are stored under: stored in `blobs`, or only
/// named, as the store would name them, when there is none.
fn stored(
    blobs: Option<&BlobStore>,
    bytes: &[u8],
    pins: &mut Vec<worth_store::BlobPin>,
) -> Result<BlobRef, Error> {
    match blobs {
        Some(blobs) => store_blob(blobs, bytes, pins),
        None => Ok(blob_ref(bytes)),
    }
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
