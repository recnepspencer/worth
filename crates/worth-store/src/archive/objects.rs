//! Replica packets carry the same inventory and parts as an archive.
//! The one-frame envelope supplies the stamp and chain instead of a range header.
use super::{
    encode_inventory, hex, inventory_digest, BackupArchive, BackupRequest, Digest, RecoveryLimits,
};
use crate::little_endian::{LeReader, LeWriter};
use crate::{BlobCharges, BlobId, BlobStore, DirectoryMode, Error, RamDisk, RamMedia};
use std::sync::Arc;
use worth_id::usize_to_u64;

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
        Self::on_media(
            Arc::new(RamMedia::new(&RamDisk::new())),
            DirectoryMode::CreateOnly,
        )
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
        out: &mut LeWriter,
        limits: RecoveryLimits,
    ) -> Result<(), Error> {
        let mut archive = Self::scratch()?;
        let (count, bytes, digest) =
            archive.write_dependencies(from, refs, [0; 32], false, limits)?;
        let ns = format!("r-{}", hex(&[0; 32]));
        out.u64(count).u64(bytes).bytes(&digest);
        archive.pack_inventory(&ns, count, None, out, limits)
    }

    pub(crate) fn unpack_blobs(
        mut input: LeReader<'_>,
        to: &BlobStore,
        limits: RecoveryLimits,
    ) -> Result<BlobCharges, Error> {
        let count = input.u64()?;
        let bytes = input.u64()?;
        let digest = input.array()?;
        super::format::check(count, limits.max_parts)?;
        let archive = Self::scratch()?;
        let ns = format!("r-{}", hex(&[0; 32]));
        archive.unpack_inventory(&ns, count, input.rest(), limits)?;
        let contents =
            archive.inventory((count, bytes), [0; 32], None, digest, limits, Some(to))?;
        Ok(contents.blobs)
    }
}
