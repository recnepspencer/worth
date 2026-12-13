//! Settle against the live head or its affected checkpoint targets.
//! Each emission phase can declare subjects and reach new readers.
//! All phases stay private until the transaction passes the writer fence.

mod reads;

use std::collections::BTreeSet;

use sha2::{Digest, Sha256};
use worth_exec::{CancellationToken, ExecutionRequestPolicy, Work};
use worth_id::{u32_to_usize, usize_to_u64, EntityId, SchemaAspectId};
use worth_signal::NodeId;
use worth_store::BlobStore;
use worth_value::{BlobRef, Value};

use self::reads::fence_reads;
use super::seal::store_blob;
use super::tx::Tx;
use crate::constraints::{check_shape, move_claims, Held, Observation};
use crate::derived::{blob_ref, commit_phase, signal, DerivedReport, DerivedState, Target};
use crate::rows::{aspect_key, locate, phase_stamp, Cell, RowChange, Scope, AUTHORED, OUTPUTS};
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
        tx.detach_unplaced()?;
        return Ok(None);
    }
    let base = tx.rows.base().clone();
    let clock = tx.commit_clock()?;
    let authored = phase_rows(&base, &changes, clock)?;
    let mut state = tx.base.derived.scratch(tx.branch).for_changes(
        &schema,
        tx.branch,
        tx.reference.head,
        (&base, &authored),
        &changes,
        &tx.base.pages,
    )?;
    let previewer = tx.previewer.clone();
    let observes = |entity, field| match &previewer {
        Some(sees) => sees(entity, Observation::Field(field, None)),
        None => Ok(true),
    };
    let (_, refreshed) = commit_phase(
        &mut state,
        &schema,
        &authored,
        &changes.iter().collect::<Vec<_>>(),
        phase_stamp(clock, AUTHORED),
        &observes,
    )?;
    fence_reads(tx, &state, &refreshed)?;
    let mut targets = BTreeSet::new();
    let mut report = DerivedReport::default();
    let mut materialized = (changes, authored);
    let mut phase = OUTPUTS;
    let levels = schema.derived().iter().filter(|d| d.keyed()).count();
    if levels != 0 {
        tx.rows.enter_phase(phase);
        let result = super::emissions::retract_deleted(tx, &materialized.0);
        tx.rows.enter_phase(AUTHORED);
        result?;
        if advance_outputs(tx, &mut state, &mut materialized, phase, &observes)? {
            phase += 1;
        }
    }
    let mut remaining = levels;
    loop {
        let (mut touched, changed) = settle_passes(
            &mut state,
            &schema,
            (&materialized.1, &materialized.0, clock),
            work,
            &observes,
            &mut report,
        )?;
        fence_reads(tx, &state, &touched)?;
        // A rebased or replayed head can hold a row different from the
        // previous graph value. Reconcile equal evaluations as well.
        touched.extend(changed);
        touched.sort_unstable();
        touched.dedup();
        for node in &touched {
            if let Some(target) = state.target_of(*node) {
                state.touch(target);
                targets.insert(target);
            }
        }
        tx.rows.enter_phase(phase);
        let result = materialize(tx, &state, &touched, blobs);
        tx.rows.enter_phase(AUTHORED);
        if !result?
            || !advance_outputs(tx, &mut state, &mut materialized, phase, &observes)?
            || state.unsettled().is_empty()
        {
            if tx.imported.source.is_none() {
                break;
            }
            phase = next_phase(phase)?;
            tx.rows.enter_phase(phase);
            let detached = tx.detach_unplaced();
            tx.rows.enter_phase(AUTHORED);
            if !detached?
                || !advance_outputs(tx, &mut state, &mut materialized, phase, &observes)?
                || state.unsettled().is_empty()
            {
                break;
            }
            remaining = levels;
        } else {
            remaining = remaining
                .checked_sub(1)
                .ok_or(Error::Schema("cyclic emitted subject dependency"))?;
        }
        phase = next_phase(phase)?;
    }
    if levels != 0 && !schema.unique().is_empty() {
        phase = next_phase(phase)?;
        tx.rows.enter_phase(phase);
        let result = super::emissions::claims(tx, &materialized.0);
        tx.rows.enter_phase(AUTHORED);
        result?;
        advance_outputs(tx, &mut state, &mut materialized, phase, &observes)?;
    }
    report.loaded_targets = state.loaded_targets();
    Ok(Some(Settlement {
        state,
        report,
        targets,
        materialized,
    }))
}

fn next_phase(phase: u16) -> Result<u16, Error> {
    phase
        .checked_add(1)
        .filter(|p| *p != crate::rows::REPOINTED)
        .ok_or(Error::Schema("too many emission levels"))
}

fn advance_outputs(
    tx: &mut Tx,
    state: &mut DerivedState,
    materialized: &mut (Vec<RowChange>, crate::rows::RowSpace),
    phase: u16,
    observes: &dyn Fn(EntityId, SchemaAspectId) -> Result<bool, Error>,
) -> Result<bool, Error> {
    let changes = tx.rows.changes()?;
    let outputs: Vec<_> = changes.iter().filter(|c| c.phase == phase).collect();
    if outputs.is_empty() {
        return Ok(false);
    }
    let clock = tx.commit_clock()?;
    let rows = phase_rows(tx.rows.base(), &changes, clock)?;
    state.admit_outputs(
        &tx.schema,
        (&materialized.1, &rows),
        (&materialized.0, &outputs),
        clock,
        observes,
    )?;
    let (_, refreshed) = commit_phase(
        state,
        &tx.schema,
        &rows,
        &outputs,
        phase_stamp(clock, phase),
        observes,
    )?;
    fence_reads(tx, state, &refreshed)?;
    *materialized = (changes, rows);
    Ok(true)
}

/// Settles `tx`'s derived outputs exactly as its seal will, storing no
/// blob: a merge preview judges the outputs its merge commit would land,
/// and the unique claims they move.
pub fn settle_unsealed(tx: &mut Tx, workers: ExecutionRequestPolicy) -> Result<(), Error> {
    let work = Work::new(workers, tx.budget, CancellationToken::never());
    settle_derived(tx, &work, None).map(drop)
}

/// Resolve any new dependencies discovered while settling before
/// fencing the final read sets and materializing their outputs.
fn settle_passes(
    state: &mut DerivedState,
    schema: &Schema,
    (authored, changes, clock): (&crate::rows::RowSpace, &[RowChange], u64),
    work: &Work,
    observes: &dyn Fn(EntityId, SchemaAspectId) -> Result<bool, Error>,
    report: &mut DerivedReport,
) -> Result<(Vec<NodeId>, Vec<NodeId>), Error> {
    let (mut touched, mut changed) = (Vec::new(), Vec::new());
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
        if state.expand(schema, changes, &unsettled, clock, observes)? {
            continue;
        }
        let woken = state.wake_readers_of(settled.changed().iter().copied());
        touched.extend(unsettled);
        changed.extend_from_slice(settled.changed());
        if woken.is_empty() {
            return Ok((touched, changed));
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
    let schema = tx.schema.clone();
    let mut keyed = false;
    for node in settled {
        let Some((decl, entity)) = state.target_of(*node) else {
            continue;
        };
        let produced = state
            .graph
            .peek(*node)
            .map_err(signal)?
            .ok_or_else(|| Error::Producer("a settled output is missing".into()))?;
        let declared = schema
            .derived()
            .get(u32_to_usize(decl))
            .ok_or(Error::Schema("a derived target names no declaration"))?;
        let aspect = declared.output;
        if (declared.keyed() || produced.is_err())
            && let Some(observes) = &tx.previewer
            && !observes(entity, Observation::Field(aspect, Some(&tx.rows)))?
        {
            continue;
        }
        let (output, emitted) = produced.as_ref().map_err(|error| match error {
            ProducerFailure::Store(fault) => Error::Store((**fault).clone()),
            ProducerFailure::Refused(reason) => Error::Producer(reason.clone()),
        })?;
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
        if declared.keyed() {
            super::emissions::materialize(tx, declared, entity, placement, emitted)?;
            keyed = true;
        }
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
        if !tx.schema.unique().is_empty() && !tx.schema.emitted(entity.table()) {
            released.push((entity, placement, aspect, current));
            taken.push((entity, placement, aspect, after.clone()));
        }
        rows.push((key, after));
    }
    let observes = tx.previewer.as_ref();
    move_claims(&tx.schema, &mut tx.rows, (&released, &taken), observes)?;
    let wrote = keyed || !rows.is_empty();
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
