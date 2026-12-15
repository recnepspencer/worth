use super::holds_blob;
use crate::commit::{emissions, seal::store_blob, Tx};
use crate::constraints::{check_shape, move_claims, Held, Observation};
use crate::derived::{blob_ref, signal, DerivedState};
use crate::rows::{aspect_key, locate, Cell, Scope};
use crate::schema::{DerivedOutput, ProducerFailure};
use crate::Error;
use worth_signal::NodeId;
use worth_store::BlobStore;
use worth_value::{BlobRef, Value};

/// Writes each settled output that differs from its row, or removes the
/// row of an output that produces none. The
/// unique claims the outputs move are moved together, every release before
/// any claim ([`move_claims`]), so outputs exchanging values in one commit
/// never collide. A producer refusal refuses the commit (a preview, only
/// where its reader observes the output). `blobs` is `None`
/// for a preview, which stores nothing: a blob output names the reference
/// the store would answer.
pub(super) fn materialize(
    tx: &mut Tx,
    state: &DerivedState,
    settled: &[NodeId],
    blobs: Option<&BlobStore>,
    names: &mut emissions::Pending,
) -> Result<(), Error> {
    let (mut released, mut taken): (Vec<Held>, Vec<Held>) = (Vec::new(), Vec::new());
    let mut rows = Vec::with_capacity(settled.len());
    let schema = tx.schema.clone();
    let mut waiting = settled.to_vec();
    while !waiting.is_empty() {
        let mut later = Vec::new();
        for node in &waiting {
            let Some((decl, entity)) = state.target_of(*node) else {
                continue;
            };
            // Another set of the wave may still take over a row or its root.
            if names.leaving(tx, entity)? {
                later.push(*node);
                continue;
            }
            let produced = state
                .graph
                .peek(*node)
                .map_err(signal)?
                .ok_or_else(|| Error::Producer("a settled output is missing".into()))?;
            let declared = schema.numbered(decl)?;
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
                emissions::materialize(tx, declared, entity, placement, emitted, names)?;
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
        if later.len() == waiting.len() {
            break;
        }
        waiting = later;
    }
    emissions::erase_unclaimed(tx, names)?;
    let observes = tx.previewer.as_ref();
    move_claims(&tx.schema, &mut tx.rows, (&released, &taken), observes)?;
    for (key, after) in rows {
        match after {
            _ if locate(&mut tx.rows, key.entity())?.is_none() => {}
            Some(after) => tx.rows.put(key, after)?,
            None => tx.rows.delete(key)?,
        }
    }
    Ok(())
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
