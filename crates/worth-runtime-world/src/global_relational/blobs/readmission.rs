//! Rebuild the published custody suffix before serving a Directory Home.
use super::reference::{BlobRecord, CommittedBlob};
use super::{BlobStageDenial, BlobStaging};
use crate::head_move::blobs::ENTRY_TAG;

pub(crate) const BLOB_RECORD_BYTES: usize = 72;

impl BlobStaging {
    /// Readmits attachments from the exact original canonical receipt. The
    /// caller has already joined that receipt's creation to World publication.
    #[doc(hidden)]
    pub fn readmit_published_receipt(
        &self,
        ordinal: u64,
        bytes: &[u8],
    ) -> Result<std::sync::Arc<[super::BlobRef]>, BlobStageDenial> {
        let records = records(bytes)?;
        let mut state = self.lock()?;
        let mut parsed = Vec::new();
        for entry in records.chunks_exact(BLOB_RECORD_BYTES).map(record) {
            if (entry.object != entry.blob.digest && entry.object[..16] != self.home.bytes())
                || parsed
                    .last()
                    .is_some_and(|prior: &BlobRecord| prior.object >= entry.object)
            {
                return Err(BlobStageDenial::Unavailable);
            }
            parsed.push(entry);
        }
        if state
            .receipts
            .get(&ordinal)
            .is_some_and(|prior| prior != &parsed)
        {
            return Err(BlobStageDenial::Unavailable);
        }
        state.receipts.entry(ordinal).or_insert(parsed);
        drop(state);
        Ok(self.published_references(ordinal))
    }

    /// Admit custody from the Home's verified reachability journal.
    #[doc(hidden)]
    pub fn readmit_journal(&self, entries: &[Vec<u8>]) -> Result<(), BlobStageDenial> {
        let mut state = self.lock()?;
        for entry in entries {
            let Some(entry) = decode(entry)? else {
                continue;
            };
            let records: Vec<_> = entry
                .records
                .chunks_exact(BLOB_RECORD_BYTES)
                .map(record)
                .collect();
            for &BlobRecord { object, blob } in &records {
                if state
                    .committed
                    .insert(object, blob)
                    .is_some_and(|prior| prior != blob)
                {
                    return Err(BlobStageDenial::Unavailable);
                }
            }
            if state
                .receipts
                .insert(entry.ordinal, records.clone())
                .is_some_and(|prior| prior != records)
            {
                return Err(BlobStageDenial::Unavailable);
            }
        }
        Ok(())
    }
}

/// Retain the application's reachability witness from the bundled entry.
#[doc(hidden)]
pub fn reachability_entry(bytes: &[u8]) -> Result<Option<&[u8]>, BlobStageDenial> {
    use crate::head_move::providers::BLOB_GUARD_ENTRY;
    if bytes == BLOB_GUARD_ENTRY {
        return Ok(None);
    }
    Ok(match decode(bytes)? {
        None => Some(bytes),
        Some(entry) => (!entry.reachability.is_empty() && entry.reachability != BLOB_GUARD_ENTRY)
            .then_some(entry.reachability),
    })
}

struct Entry<'a> {
    ordinal: u64,
    reachability: &'a [u8],
    records: &'a [u8],
}

fn decode(bytes: &[u8]) -> Result<Option<Entry<'_>>, BlobStageDenial> {
    let Some(bytes) = bytes.strip_prefix(ENTRY_TAG) else {
        return Ok(None);
    };
    let unavailable = BlobStageDenial::Unavailable;
    let (ordinal, bytes) = bytes.split_first_chunk::<8>().ok_or(unavailable)?;
    let (reachability_len, bytes) = bytes.split_first_chunk::<8>().ok_or(unavailable)?;
    let reachability_len =
        usize::try_from(u64::from_le_bytes(*reachability_len)).map_err(|_| unavailable)?;
    let (reachability, bytes) = bytes
        .split_at_checked(reachability_len)
        .ok_or(unavailable)?;
    Ok(Some(Entry {
        ordinal: u64::from_le_bytes(*ordinal),
        reachability,
        records: records(bytes)?,
    }))
}

fn records(bytes: &[u8]) -> Result<&[u8], BlobStageDenial> {
    let unavailable = BlobStageDenial::Unavailable;
    let (count, records) = bytes.split_first_chunk::<4>().ok_or(unavailable)?;
    let count = u32::from_le_bytes(*count) as usize;
    if count > super::MAX_STAGINGS || count.checked_mul(BLOB_RECORD_BYTES) != Some(records.len()) {
        return Err(unavailable);
    }
    Ok(records)
}

fn record(bytes: &[u8]) -> BlobRecord {
    BlobRecord {
        object: bytes[..32].try_into().expect("fixed object width"),
        blob: CommittedBlob {
            digest: bytes[32..64].try_into().expect("fixed digest width"),
            byte_len: u64::from_le_bytes(bytes[64..].try_into().expect("fixed length width")),
        },
    }
}
