//! Scratch helpers and archive range blob dependency writing.
use super::{
    encode_inventory, hex, inventory_digest, BackupArchive, BackupRequest, Digest, RecoveryLimits,
};
use crate::media::ScratchMedia;
use crate::{BlobCharges, BlobStore, Error, Media, RamDisk, RamMedia};
use std::sync::Arc;
use worth_id::usize_to_u64;

/// Where a packed replica stream goes, piece by piece.
pub(crate) type Pack<'a> = dyn FnMut(&[u8]) -> Result<(), Error> + 'a;

/// Where a transfer stages its scratch archive.
#[derive(Clone, Copy)]
pub(crate) enum Scratch<'a> {
    /// Private RAM, for a transfer that fits one packet.
    Ram,
    /// A fresh namespace under a directory of an open store's media,
    /// which that store sweeps when it reopens.
    Media(&'a Arc<dyn Media>, &'static str),
}

impl Scratch<'_> {
    pub(crate) fn media(self) -> Arc<dyn Media> {
        match self {
            Self::Ram => Arc::new(RamMedia::new(&RamDisk::new())),
            Self::Media(media, dir) => ScratchMedia::fresh(media.clone(), dir),
        }
    }
}

impl BackupArchive {
    pub(crate) fn scratch() -> Result<Self, Error> {
        Self::scratch_in(Scratch::Ram)
    }

    /// A scratch archive is never reopened, so it writes no marker: a
    /// replica seed the export refuses leaves the media untouched.
    pub(crate) fn scratch_in(scratch: Scratch<'_>) -> Result<Self, Error> {
        let media = scratch.media();
        if !media.list("")?.is_empty() {
            return Err(Error::DirectoryOccupied);
        }
        Ok(Self {
            private: false,
            _lock: media.lock()?,
            media,
        })
    }

    /// Writes the blob closure of an archive range interval.
    pub(super) fn write_dependencies(
        &mut self,
        from: &BlobStore,
        refs: BlobCharges,
        attempt: Digest,
        retry: super::range::RangeWrite,
        limits: RecoveryLimits,
    ) -> Result<(u64, u64, Digest), Error> {
        let mut parts = self.parts(
            BackupRequest {
                attempt,
                deployment: [0; 32],
                limits,
            },
            Some(retry),
        );
        for (id, len) in refs {
            let reader = from.reader(id)?;
            if reader.len() != len {
                return Err(Error::ArchiveDiverged);
            }
            parts.blob(reader)?;
        }
        let inventory = encode_inventory(&parts.parts);
        let count = usize_to_u64(parts.parts.len());
        let name = format!("r-{}-inventory", hex(&attempt));
        parts.archive.range_part(&name, &inventory, retry)?;
        Ok((count, parts.bytes, inventory_digest(count, &inventory)))
    }
}
