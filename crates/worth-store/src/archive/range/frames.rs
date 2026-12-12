//! The interval header binds the inventory, only known after interpreting
//! every frame. Write the unreferenced body during that pass, then bind it
//! to the final header during the mandatory readback. A surviving successor
//! permits only comparison, never a rewrite.
use super::{hex, namespace, sync_full, BackupArchive, Digest, Error, Pending, RecoveredRecord};
use crate::BlobCharges;
use worth_id::{usize_to_u64, Derivation, Domain};

const BATCH: usize = 1 << 20;

pub(super) struct Frames {
    pub(super) blobs: BlobCharges,
    pub(super) epoch: u32,
    pub(super) prefix: Digest,
    pub(super) len: u64,
    pub(super) file: String,
    pub(super) digest: Digest,
}

impl Pending<'_> {
    pub(super) fn stream<E: From<Error>>(
        &self,
        archive: &BackupArchive,
        mut references: impl FnMut(&RecoveredRecord) -> Result<BlobCharges, E>,
        classify: impl Fn(Error) -> Error,
    ) -> Result<Frames, E> {
        let file = format!("r-{}-frames", hex(&namespace(self.prev, self.end)));
        let media = archive.media.as_ref();
        let retry = self.existing.is_some();
        if !retry && media.stat(&file)?.is_some() {
            media.truncate(&file, 0)?;
        }
        let mut len = 0u64;
        let mut flush = |bytes: &[u8]| -> Result<(), Error> {
            if retry {
                if media
                    .read_range(&file, len, bytes.len())
                    .map_err(|_| Error::ArchiveDiverged)?
                    != bytes
                {
                    return Err(Error::ArchiveDiverged);
                }
            } else {
                media.write_at(&file, len, bytes)?;
            }
            len = len
                .checked_add(usize_to_u64(bytes.len()))
                .ok_or(Error::Exhausted)?;
            Ok(())
        };
        let mut blobs = BlobCharges::new();
        let mut epoch = self.a.floor;
        let mut prefix = self.prev.prefix;
        let mut hash = Derivation::new(Domain::RecoveryRange);
        let mut batch = Vec::new();
        let stream = self.base.stream();
        for frame in self.cursor.frames(epoch) {
            let (bytes, record) = frame.map_err(&classify)?;
            blobs.extend(references(&record)?);
            epoch = record.stamp().epoch().get();
            prefix = stream.link(prefix, record.stamp(), 1, record.payload());
            let size = usize_to_u64(bytes.len()).to_le_bytes();
            hash = hash.fixed(&size).fixed(&bytes);
            batch.extend_from_slice(&size);
            if bytes.len() >= BATCH {
                flush(&batch)?;
                batch.clear();
                flush(&bytes)?;
            } else {
                batch.extend_from_slice(&bytes);
                if batch.len() >= BATCH {
                    flush(&batch)?;
                    batch.clear();
                }
            }
        }
        if !batch.is_empty() {
            flush(&batch)?;
        }
        if !retry {
            sync_full(media, &file)?;
        }
        Ok(Frames {
            blobs,
            epoch,
            prefix,
            len,
            file,
            digest: hash.finish(),
        })
    }
}

pub(super) fn readback(
    archive: &BackupArchive,
    file: &str,
    len: u64,
    expected: Digest,
    mut interval: Derivation,
) -> Result<Digest, Error> {
    if archive.media.stat(file)? != Some(len) {
        return Err(Error::ArchiveDiverged);
    }
    let mut read = archive.media.range_reader(file)?;
    let mut offset = 0;
    let mut hash = Derivation::new(Domain::RecoveryRange);
    while offset < len {
        let n = usize::try_from(len - offset)
            .unwrap_or(usize::MAX)
            .min(BATCH);
        let bytes = read(offset, n)?;
        hash = hash.fixed(&bytes);
        interval = interval.fixed(&bytes);
        offset += usize_to_u64(n);
    }
    if hash.finish() != expected {
        return Err(Error::ArchiveDiverged);
    }
    Ok(interval.finish())
}
