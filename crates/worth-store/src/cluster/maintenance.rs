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
    pub(crate) fn verify_coverage(
        &self,
        t: &ClusterLeaderToken,
        coverage: Vec<LogCoord>,
    ) -> Result<(), Error> {
        let mut s = self.lock()?;
        s.authorize(t)?;
        s.accept_archive(coverage)
    }
    pub(crate) fn confirm_chain(&self, coverage: Vec<LogCoord>) -> Result<(), Error> {
        self.lock()?.confirm_chain(coverage)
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
