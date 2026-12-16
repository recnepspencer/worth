//! Replica packets carry the same inventory and parts as an archive.
//! The one-frame envelope supplies the stamp and chain instead of a range header.
use super::{
    encode_inventory, hex, inventory_digest, BackupArchive, BackupRequest, Digest, RecoveryLimits,
};
use crate::little_endian::{LeReader, LeWriter};
use crate::media::ScratchMedia;
use crate::{BlobCharges, BlobId, BlobStore, Error, Media, RamDisk, RamMedia};
use std::io::Read;
use std::sync::Arc;
use worth_id::usize_to_u64;

/// Where a packed replica stream goes, piece by piece.
pub(crate) type Pack<'a> = dyn FnMut(&[u8]) -> Result<(), Error> + 'a;

/// Where a transfer stages its scratch archive and object store.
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

impl BlobStore {
    /// Recreate retained content through verified chunks, without copying leases.
    pub fn copy_blob(&self, id: BlobId, to: &Self) -> Result<(), Error> {
        let mut writer = to.writer()?;
        self.reader(id)?.visit_chunks(|chunk| writer.push(chunk))?;
        if writer.commit()? != id {
            return Err(Error::ArchiveDiverged);
        }
        Ok(())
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
            _lock: media.lock()?,
            media,
        })
    }

    /// Both an archive interval and a replica successor carry a blob-only
    /// inventory. The caller retains the WAL charges until publication.
    pub(super) fn write_dependencies(
        &mut self,
        from: &BlobStore,
        refs: BlobCharges,
        attempt: Digest,
        retry: bool,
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

    pub(crate) fn pack_blobs(
        from: &BlobStore,
        refs: BlobCharges,
        out: &mut Pack<'_>,
        limits: RecoveryLimits,
        scratch: Scratch<'_>,
    ) -> Result<(), Error> {
        let mut archive = Self::scratch_in(scratch)?;
        let (count, bytes, digest) =
            archive.write_dependencies(from, refs, [0; 32], false, limits)?;
        let ns = format!("r-{}", hex(&[0; 32]));
        let mut head = LeWriter::with_capacity(OBJECTS_HEAD);
        head.u64(count).u64(bytes).bytes(&digest);
        out(&head.finish())?;
        archive.pack_inventory(&ns, count, None, out, limits)
    }

    /// Reads a blob closure from `input` to its end into `to`.
    pub(crate) fn unpack_blobs(
        input: &mut dyn Read,
        to: &BlobStore,
        limits: RecoveryLimits,
        scratch: Scratch<'_>,
    ) -> Result<BlobCharges, Error> {
        let mut head = [0; OBJECTS_HEAD];
        input
            .read_exact(&mut head)
            .map_err(|_| super::bad("short replica objects"))?;
        let mut head = LeReader::new("replica objects", &head);
        let count = head.u64()?;
        let bytes = head.u64()?;
        let digest = head.array()?;
        super::format::check(count, limits.max_parts)?;
        let archive = Self::scratch_in(scratch)?;
        let ns = format!("r-{}", hex(&[0; 32]));
        archive.unpack_inventory(&ns, count, input, limits)?;
        let contents =
            archive.inventory((count, bytes), [0; 32], None, digest, limits, Some(to))?;
        Ok(contents.blobs)
    }
}

/// `count || bytes || inventory digest` ahead of a blob closure.
const OBJECTS_HEAD: usize = 8 + 8 + 32;
