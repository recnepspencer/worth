//! Native chunks, once each, concatenated in inventory order. The existing
//! authenticated lengths determine every offset, including short tails.
//! No separate index or filenames supplied by the archive.
use super::{bad, hex, BackupParts, CHUNK};
use crate::{media::sync_full, Error};
use worth_id::usize_to_u64;

pub(super) fn path(ns: &str) -> String {
    format!("{ns}-chunks")
}

impl BackupParts<'_> {
    pub(super) fn copy_chunks(&self) -> Result<(), Error> {
        if self.chunks.is_empty() {
            return Ok(());
        }
        let mut ns = hex(&self.request.attempt);
        if self.range_retry.is_some() {
            ns.insert_str(0, "r-");
        }
        let name = path(&ns);
        let media = self.archive.media.as_ref();
        let retry = self.range_retry == Some(true);
        if !retry && media.stat(&name)?.is_some() {
            // Only a range with no surviving descriptor can own orphans.
            if self.range_retry.is_none() {
                return Err(Error::DirectoryOccupied);
            }
            media.truncate(&name, 0)?;
        }
        let mut offset = 0;
        let mut batch = Vec::new();
        let mut flush = |bytes: &[u8]| {
            if !retry {
                media.write_at(&name, offset, bytes)?;
                if self.range_retry.is_some() {
                    sync_full(media, &name)?;
                }
            }
            // A pending descriptor may only be confirmed byte for byte.
            // Bases have a separate full readback before publication.
            if self.range_retry.is_some()
                && media
                    .read_range(&name, offset, bytes.len())
                    .map_err(|_| Error::ArchiveDiverged)?
                    != bytes
            {
                return Err(Error::ArchiveDiverged);
            }
            offset += usize_to_u64(bytes.len());
            Ok(())
        };
        for (&digest, &source) in &self.chunks {
            let pin = self.pins.get(source).ok_or(bad("missing source pin"))?;
            let len = *self
                .parts
                .get(&(CHUNK, digest))
                .ok_or(bad("missing chunk"))?;
            // The blob owner checks the segment frame, CRC, length and SHA-256.
            batch.extend_from_slice(&pin.read_chunk(&digest, len)?);
            if batch.len() >= 4 << 20 {
                flush(&batch)?;
                batch.clear();
            }
        }
        if !batch.is_empty() {
            flush(&batch)?;
        }
        if self.range_retry.is_none() {
            sync_full(media, &name)?;
        }
        if media.stat(&name)? != Some(offset) {
            return Err(Error::ArchiveDiverged);
        }
        Ok(())
    }
}
