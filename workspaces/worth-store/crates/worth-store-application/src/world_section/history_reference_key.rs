//! Store custody for the Home's durable occurrence-reference blinding key.

use std::sync::{Mutex, OnceLock};

use hmac::{Hmac, Mac};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{
    DurableCompositeCommitIdentity, HomeIncarnationDomain, HomeSeparatedIdentity,
};
use worth_runtime_world::facade::WorldDurableMediumDenial as Denial;
use worth_store::physical_runtime::{
    AnchoredRecordName, AnchoredRecordPublication, PhysicalMutationDeadline,
};

use super::ApplicationWorldMedium;

const KEY_ANCHOR: &str = "home.history-reference-key";
const MAGIC: &[u8; 8] = b"WHREFK01";
const FRAME_BYTES: usize = MAGIC.len() + 32;

#[derive(Default)]
pub(super) struct HistoryReferenceKeyCache {
    key: OnceLock<[u8; 32]>,
    initialization: Mutex<()>,
}

impl HistoryReferenceKeyCache {
    fn get_or_load(
        &self,
        medium: &ApplicationWorldMedium,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<&[u8; 32], Denial> {
        if let Some(key) = self.key.get() {
            return Ok(key);
        }
        let _initialization = self
            .initialization
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        request.consult().map_err(Denial::Request)?;
        if let Some(key) = self.key.get() {
            return Ok(key);
        }
        let key = load_or_publish(medium, request)?;
        Ok(self.key.get_or_init(|| key))
    }
}

pub(super) fn blind(
    medium: &ApplicationWorldMedium,
    request: &ExecutionRequest<'_, '_>,
    commit: DurableCompositeCommitIdentity,
) -> Result<[u8; 32], Denial> {
    if commit.owner() != medium.binding.owner() {
        return Err(Denial::Unavailable);
    }
    // A fork copies its origin's key with the rest of the store; the domain is
    // what keeps one Home's references from naming the other's occurrences.
    let domain = medium
        .binding
        .incarnation_domain()
        .ok_or(Denial::Unavailable)?;
    request.consult().map_err(Denial::Request)?;
    let key = medium.history_reference_key.get_or_load(medium, request)?;
    Ok(blind_occurrence(key, domain, commit))
}

pub(crate) fn blind_occurrence(
    key: &[u8; 32],
    domain: HomeIncarnationDomain,
    commit: DurableCompositeCommitIdentity,
) -> [u8; 32] {
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key).expect("HMAC admits every 32-byte key");
    mac.update(b"worth-query:history-reference:v2:durable-occurrence");
    mac.update(&domain.separate(HomeSeparatedIdentity::HistoryReference, b""));
    mac.update(&commit.owner().home().bytes());
    mac.update(&commit.owner().slot().get().to_le_bytes());
    mac.update(&commit.ordinal().to_le_bytes());
    mac.finalize().into_bytes().into()
}

fn load_or_publish(
    medium: &ApplicationWorldMedium,
    request: &ExecutionRequest<'_, '_>,
) -> Result<[u8; 32], Denial> {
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
        return bytes.try_into().map_err(|_| Denial::Unavailable);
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
    Ok(key)
}
