//! Only committed points can seed a checkpoint or an import-only copy.
use super::{ClusterLeaderToken, Voter};
use crate::{BlobCharges, ClusterGenesis, Error, LogCoord};

impl Voter {
    pub(crate) fn archivable(
        &self,
        t: &ClusterLeaderToken,
        lsn: u64,
    ) -> Result<(Vec<u8>, LogCoord, BlobCharges), Error> {
        let s = self.lock()?;
        s.authorize(t)?;
        if lsn > s.durable.committed.lsn {
            return Err(Error::OutsideCoverage);
        }
        Ok((s.wire_frame(lsn)?, s.coord(lsn)?, s.references(lsn)?))
    }
    pub(crate) fn verify_tip(&self, through: u64, digest: [u8; 32]) -> Result<(), Error> {
        let mut s = self.lock()?;
        let point = s.coord(through)?;
        if point.lsn > s.durable.committed.lsn || point.digest != digest {
            return Err(Error::ArchiveDiverged);
        }
        if s.durable.archived.is_some() {
            s.acknowledge_archive(point)?
        }
        Ok(())
    }
    pub(crate) fn verify_extension(&self, anchor: LogCoord, tip: LogCoord) -> Result<(), Error> {
        let mut s = self.lock()?;
        s.health.check()?;
        if s.durable.archived.is_none()
            || !matches!(s.role, super::Role::Follower(_))
            || s.durable.committed != anchor
            || tip.lsn <= anchor.lsn
            || tip.term < anchor.term
        {
            return Err(Error::ArchiveDiverged);
        }
        // Volatile until the exact snapshot and archive cut publish together.
        s.archive_verified = Some((anchor, tip));
        Ok(())
    }
    pub fn genesis(&self) -> Result<ClusterGenesis, Error> {
        Ok(self.lock()?.durable.config.genesis)
    }
    pub fn checkpoint(
        &self,
        t: &ClusterLeaderToken,
        point: LogCoord,
        bytes: &[u8],
    ) -> Result<(), Error> {
        let mut s = self.lock()?;
        s.authorize(t)?;
        let snapshot = s.snapshot(point, bytes)?;
        let local = s.durable.config.local;
        s.install(local, snapshot)
    }
    pub(crate) fn image_data(&self, t: &ClusterLeaderToken) -> Result<Option<ImageData>, Error> {
        let s = self.lock()?;
        s.authorize(t)?;
        let Some(snapshot) = s.installed()? else {
            return Ok(None);
        };
        Ok(Some((
            snapshot,
            s.storage.clone(),
            s.object(snapshot.image())?,
        )))
    }
}
impl super::ClusterStore {
    fn references(&self, lsn: u64) -> Result<BlobCharges, Error> {
        let bytes = self.frame(lsn)?;
        let mut refs = BlobCharges::new();
        for raw in super::log::decode(&bytes)?.dependencies.as_chunks::<32>().0 {
            let id = crate::BlobId::from_bytes(*raw);
            refs.insert(id, self.storage.blobs.reader(id)?.len());
        }
        Ok(refs)
    }
}
type ImageData = (
    super::ClusterSnapshot,
    std::sync::Arc<crate::Store>,
    Vec<u8>,
);
