//! Settle against the live head or its affected checkpoint targets.
//! Each emission phase can declare subjects and reach new readers.
//! All phases stay private until the transaction passes the writer fence.

mod materialize;
mod reads;
use crate::constraints::Observation;
use crate::schema::Schema;
use materialize::materialize;

use std::collections::BTreeSet;

use worth_exec::{CancellationToken, ExecutionRequestPolicy, Work};
use worth_id::{u32_to_usize, EntityId, SchemaAspectId};
use worth_signal::NodeId;
use worth_store::BlobStore;

use self::reads::fence_reads;
use super::tx::Tx;
use crate::derived::{commit_phase, signal, DerivedReport, DerivedState, Target};
use crate::rows::{phase_stamp, RowChange, AUTHORED, OUTPUTS};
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
        (&base, &authored),
        &changes.iter().collect::<Vec<_>>(),
        phase_stamp(clock, AUTHORED),
        &observes,
    )?;
    fence_reads(tx, &state, &refreshed)?;
    let mut targets = BTreeSet::new();
    let mut report = DerivedReport::default();
    let mut indexes = schema.staged_indexes().then(|| tx.indexes.clone());
    if let Some(roots) = &mut indexes {
        roots.advance_stage(&schema, &authored, changes.iter())?;
    }
    let mut materialized = (changes, authored);
    let mut phase = OUTPUTS;
    let levels = schema.derived().iter().filter(|d| d.keyed()).count();
    if levels != 0 {
        tx.rows.begin_stage();
        tx.rows.enter_phase(phase);
        let result = super::emissions::prepare_children(tx, &materialized.0);
        tx.rows.enter_phase(AUTHORED);
        result?;
        if advance_outputs(
            tx,
            &mut state,
            &mut materialized,
            phase,
            &observes,
            indexes.as_mut(),
        )? {
            phase += 1;
        }
    }
    let mut remaining = levels;
    loop {
        let (mut touched, changed) = if let Some(roots) = &indexes {
            let accepted =
                state.settle_stage(&schema, &materialized.1, roots, work, &mut report)?;
            if state.expand(&schema, &materialized.0, &accepted, clock, &observes)? {
                continue;
            }
            for target in state.wake_readers_of(accepted.iter().copied()) {
                state.declare_for_phase(&schema, &materialized.1, target, &observes)?;
            }
            (accepted, Vec::new())
        } else {
            settle_passes(
                &mut state,
                &schema,
                (&materialized.1, &materialized.0, clock),
                work,
                &observes,
                &mut report,
            )?
        };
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
        tx.rows.begin_stage();
        tx.rows.enter_phase(phase);
        let result = materialize(tx, &state, &touched, blobs);
        tx.rows.enter_phase(AUTHORED);
        result?;
        let advanced = advance_outputs(
            tx,
            &mut state,
            &mut materialized,
            phase,
            &observes,
            indexes.as_mut(),
        )?;
        if !state.has_unsettled() {
            if tx.imported.source.is_none() {
                break;
            }
            phase = next_phase(phase)?;
            tx.rows.begin_stage();
            tx.rows.enter_phase(phase);
            let detached = tx.detach_unplaced();
            tx.rows.enter_phase(AUTHORED);
            detached?;
            if !advance_outputs(
                tx,
                &mut state,
                &mut materialized,
                phase,
                &observes,
                indexes.as_mut(),
            )? || !state.has_unsettled()
            {
                break;
            }
            remaining = levels;
        } else if !advanced {
            continue;
        } else if indexes.is_none() {
            remaining = remaining
                .checked_sub(1)
                .ok_or(Error::Schema("cyclic emitted subject dependency"))?;
        }
        phase = next_phase(phase)?;
    }
    materialized.0 = tx.rows.changes()?;
    if levels != 0 && !schema.unique().is_empty() {
        phase = next_phase(phase)?;
        tx.rows.begin_stage();
        tx.rows.enter_phase(phase);
        let result = super::emissions::claims(tx, &materialized.0);
        tx.rows.enter_phase(AUTHORED);
        result?;
        advance_outputs(
            tx,
            &mut state,
            &mut materialized,
            phase,
            &observes,
            indexes.as_mut(),
        )?;
        materialized.0 = tx.rows.changes()?;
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
    indexes: Option<&mut crate::indexes::IndexSet>,
) -> Result<bool, Error> {
    // Read only writes in this wave. A key previously written by the
    // transaction must retire its accepted image, not its opening image.
    let mut outputs = Vec::new();
    for key in tx.rows.end_stage().into_keys() {
        outputs.push(RowChange {
            key,
            before: materialized.1.get(&key)?,
            after: tx.rows.peek(&key)?,
            phase,
        });
    }
    if outputs.is_empty() {
        return Ok(false);
    }
    let clock = tx.commit_clock()?;
    let rows = phase_rows(&materialized.1, &outputs, clock)?;
    let named: Vec<_> = outputs.iter().collect();
    state.admit_outputs(
        &tx.schema,
        (&materialized.1, &rows),
        (&materialized.0, &named),
        clock,
        observes,
    )?;
    let (_, refreshed) = commit_phase(
        state,
        &tx.schema,
        (&materialized.1, &rows),
        &named,
        phase_stamp(clock, phase),
        observes,
    )?;
    fence_reads(tx, state, &refreshed)?;
    if let Some(roots) = indexes {
        roots.advance_stage(&tx.schema, &rows, outputs.iter())?;
    }
    materialized.0.extend(outputs);
    materialized.1 = rows;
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

/// Whether `fields` already reference exactly `bytes`.
fn holds_blob(fields: Option<&[worth_value::Value]>, bytes: &[u8]) -> bool {
    use sha2::{Digest, Sha256};
    use worth_id::usize_to_u64;
    use worth_value::Value;
    match fields {
        Some([Value::Blob(blob)]) => {
            blob.length() == usize_to_u64(bytes.len())
                && blob.content_digest() == <[u8; 32]>::from(Sha256::digest(bytes))
        }
        _ => false,
    }
}
