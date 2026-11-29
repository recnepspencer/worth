//! Store custody for the Home's durable occurrence-reference blinding key.

use hmac::{Hmac, Mac};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::DurableCompositeCommitIdentity;
use worth_runtime_world::facade::WorldDurableMediumDenial as Denial;
use worth_store::physical_runtime::{
    AnchoredRecordName, AnchoredRecordPublication, PhysicalMutationDeadline,
};

use super::ApplicationWorldMedium;

const KEY_ANCHOR: &str = "home.history-reference-key";
const MAGIC: &[u8; 8] = b"WHREFK01";
const FRAME_BYTES: usize = MAGIC.len() + 32;

pub(super) struct HistoryReferenceKey([u8; 32]);

pub(super) fn blind(
    medium: &ApplicationWorldMedium,
    request: &ExecutionRequest<'_, '_>,
    commit: DurableCompositeCommitIdentity,
) -> Result<[u8; 32], Denial> {
    if commit.owner() != medium.binding.owner() {
        return Err(Denial::Unavailable);
    }
    request.consult().map_err(Denial::Request)?;
    let mut key = medium
        .history_reference_key
        .try_lock()
        .map_err(|_| Denial::PublicationBusy)?;
    if key.is_none() {
        *key = Some(load_or_publish(medium, request)?);
    }
    let key = key
        .as_ref()
        .expect("key is loaded before a reference is issued");
    let mut mac =
        Hmac::<sha2::Sha256>::new_from_slice(&key.0).expect("HMAC admits every 32-byte key");
    mac.update(b"worth-query:history-reference:v1:durable-occurrence");
    mac.update(&commit.owner().home().bytes());
    mac.update(&commit.owner().slot().get().to_le_bytes());
    mac.update(&commit.ordinal().to_le_bytes());
    Ok(mac.finalize().into_bytes().into())
}

fn load_or_publish(
    medium: &ApplicationWorldMedium,
    request: &ExecutionRequest<'_, '_>,
) -> Result<HistoryReferenceKey, Denial> {
    let serving = medium.serving()?;
    let records = serving
        .anchored_records()
        .map_err(|_| Denial::Unavailable)?;
    let anchor = AnchoredRecordName::new(KEY_ANCHOR).expect("static valid anchor name");
    if let Some(record) = records
        .read(anchor, FRAME_BYTES as u64)
        .map_err(|_| Denial::Unavailable)?
    {
        let bytes = record
            .bytes()
            .strip_prefix(MAGIC)
            .ok_or(Denial::Unavailable)?;
        let key = bytes.try_into().map_err(|_| Denial::Unavailable)?;
        return Ok(HistoryReferenceKey(key));
    }

    let mut frame = [0; FRAME_BYTES];
    frame[..MAGIC.len()].copy_from_slice(MAGIC);
    getrandom::fill(&mut frame[MAGIC.len()..]).map_err(|_| Denial::Unavailable)?;
    let milliseconds =
        crate::deadline::milliseconds(request, 30_000).map_err(|cause| match cause {
            crate::deadline::ApplicationHomeDeadlineDenial::Request(cause) => {
                Denial::Request(cause)
            }
            crate::deadline::ApplicationHomeDeadlineDenial::BelowPhysicalResolution => {
                Denial::Request(worth_execution::WorkCeilingDenial::Stopped(
                    worth_execution::MapKernelStop::DeadlineElapsed,
                ))
            }
        })?;
    let deadline =
        PhysicalMutationDeadline::after_milliseconds(milliseconds).ok_or(Denial::Unavailable)?;
    let publication = AnchoredRecordPublication::new_for_request(
        anchor,
        0,
        &frame,
        medium.placement,
        deadline,
        request,
    )
    .map_err(Denial::Request)?;
    records
        .publish(publication)
        .map_err(|_| Denial::PublicationUnresolved)?;
    let key = frame[MAGIC.len()..]
        .try_into()
        .expect("fixed-length key frame");
    Ok(HistoryReferenceKey(key))
}
