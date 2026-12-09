//! Blob staging and collection under the store simulator: whole blobs,
//! staged uploads detached mid-way and resumed later, and collection
//! passes under random limits. Collection must never take a kept blob or
//! a chunk an open lease still names.

use std::collections::BTreeMap;

use dst_court::{Rng, Trace};
use worth_store::{BlobWriter, Error, LeaseId, ReclaimLimits, Store};

use super::model::Model;

const CHUNK: usize = 64 << 10;

/// Uploads the simulator holds open or has detached, with their full
/// intended content.
#[derive(Default)]
pub struct Staging {
    open: Vec<(BlobWriter, Vec<u8>)>,
    detached: BTreeMap<LeaseId, Vec<u8>>,
}

fn content(rng: &mut Rng) -> Vec<u8> {
    let len = match rng.index(4) {
        0 => rng.range(1, 64) as usize,
        1 => rng.range(65, 4_000) as usize,
        2 => rng.range(CHUNK as u64 - 8, CHUNK as u64 + 8) as usize,
        _ => rng.range(CHUNK as u64 + 9, 2 * CHUNK as u64 + 500) as usize,
    };
    // Low-entropy content, so two blobs often share whole chunks.
    let byte = rng.below(4) as u8;
    (0..len).map(|i| byte ^ ((i / CHUNK) as u8)).collect()
}

pub fn step(
    store: &Store,
    model: &mut Model,
    staging: &mut Staging,
    rng: &mut Rng,
    step: usize,
    trace: &mut Trace,
) -> Result<(), Error> {
    match rng.index(6) {
        0 => {
            let bytes = content(rng);
            trace.op(step, format_args!("blob put len={}", bytes.len()));
            let blob = store.blobs().put(&bytes)?;
            model.blobs.insert(blob, bytes);
        }
        1 => {
            let bytes = content(rng);
            let cut = rng.index(bytes.len() + 1);
            trace.op(
                step,
                format_args!("blob stage len={} pushed={cut}", bytes.len()),
            );
            let mut writer = store.blobs().writer()?;
            writer.push(&bytes[..cut])?;
            staging.open.push((writer, bytes));
        }
        2 if !staging.open.is_empty() => {
            let (writer, bytes) = staging.open.swap_remove(rng.index(staging.open.len()));
            match rng.index(3) {
                0 => {
                    trace.op(
                        step,
                        format_args!("blob detach lease={}", writer.lease().get()),
                    );
                    staging.detached.insert(writer.lease(), bytes);
                    drop(writer);
                }
                1 => {
                    trace.op(
                        step,
                        format_args!("blob abort lease={}", writer.lease().get()),
                    );
                    writer.abort()?;
                }
                _ => finish(store, model, writer, bytes, step, trace)?,
            }
        }
        3 if !staging.detached.is_empty() => {
            let lease = *staging
                .detached
                .keys()
                .nth(rng.index(staging.detached.len()))
                .expect("in range");
            let bytes = staging.detached.remove(&lease).expect("present");
            trace.op(step, format_args!("blob resume lease={}", lease.get()));
            assert!(
                store.blobs().staged_leases().contains(&lease),
                "a detached lease stays resumable"
            );
            let writer = store.blobs().resume(lease)?;
            finish(store, model, writer, bytes, step, trace)?;
        }
        4 if !model.blobs.is_empty() => {
            let blob = *model
                .blobs
                .keys()
                .nth(rng.index(model.blobs.len()))
                .expect("in range");
            trace.op(step, format_args!("blob forget {blob}"));
            model.blobs.remove(&blob);
        }
        _ => {
            let limits = if rng.chance(1, 2) {
                ReclaimLimits::UNBOUNDED
            } else {
                ReclaimLimits::new(rng.range(1, 6), rng.range(1, 300_000))
            };
            trace.op(step, format_args!("blob reclaim limits={limits:?}"));
            let live: Vec<_> = model.blobs.keys().copied().collect();
            let report = store.blobs().reclaim_within_budget(&live, limits)?;
            trace.note(format_args!("{report:?}"));
            model.check_blobs(store)?;
            for lease in staging.detached.keys() {
                assert!(
                    store.blobs().staged_leases().contains(lease),
                    "collection keeps every staged lease"
                );
            }
        }
    }
    Ok(())
}

/// Completes an upload from wherever its writer stands and checks the
/// committed blob byte-for-byte.
fn finish(
    store: &Store,
    model: &mut Model,
    mut writer: BlobWriter,
    bytes: Vec<u8>,
    step: usize,
    trace: &mut Trace,
) -> Result<(), Error> {
    let from = writer.len() as usize;
    trace.op(
        step,
        format_args!(
            "blob finish lease={} from={from} len={}",
            writer.lease().get(),
            bytes.len()
        ),
    );
    writer.push(&bytes[from..])?;
    let blob = writer.commit()?;
    assert_eq!(
        store.blobs().read_all(blob)?,
        bytes,
        "a finished upload reads back whole"
    );
    model.blobs.insert(blob, bytes);
    Ok(())
}

/// After a crash every handle is gone; a lease the reopened store still
/// lists must resume to the same content.
pub fn reopened(staging: &mut Staging, store: &Store) {
    staging.open.clear();
    let listed = store.blobs().staged_leases();
    staging.detached.retain(|lease, _| listed.contains(lease));
}
