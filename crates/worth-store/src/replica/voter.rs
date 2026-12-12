use crate::{
    ClusterLeaderToken, Error, PageRef, ReplicaBinding, ReplicaPoint, ReplicaTransfer, Voter,
};
impl Voter {
    pub fn restore_snapshot(
        &self,
        t: &ClusterLeaderToken,
    ) -> Result<Option<(PageRef, u64)>, Error> {
        let Some((snapshot, storage, bytes)) = self.image_data(t)? else {
            return Ok(None);
        };
        let genesis = self.genesis()?;
        let chain = ReplicaTransfer::voter_image(&bytes)?;
        let base = chain.base();
        let receipt = base.receipt();
        let cut = receipt.cut;
        let p = snapshot.point();
        if cut.lineage != genesis.lineage
            || cut.release != genesis.release
            || cut.home != genesis.home
            || cut.through != p.lsn
            || u64::from(cut.epoch) != p.term
            || receipt.base_prefix() != p.digest
        {
            return Err(Error::ArchiveDiverged);
        }
        for &id in base.blobs().keys() {
            if storage.blobs.put(&chain.blobs().read_all(id)?)? != id {
                return Err(Error::ArchiveDiverged);
            }
        }
        let top = base.rehydrate(&storage.pages, ReplicaTransfer::limits())?;
        self.authorize(t)?;
        Ok(Some((top, p.lsn)))
    }
    /// The import-only log stores publication payloads and original stamps.
    /// It cannot acknowledge a voter append or campaign from these bytes.
    pub fn replica_next(
        &self,
        t: &ClusterLeaderToken,
        binding: ReplicaBinding,
        after: ReplicaPoint,
        through: u64,
    ) -> Result<Option<ReplicaTransfer>, Error> {
        let genesis = self.genesis()?;
        if binding.lineage != genesis.lineage
            || binding.release != genesis.release
            || after.lsn > through
        {
            return Err(Error::ArchiveDiverged);
        }
        if after.lsn == through {
            return Ok(None);
        }
        let lsn = after.lsn.checked_add(1).ok_or(Error::Exhausted)?;
        let (storage, _) = self.recovery(t)?;
        let (bytes, position, refs) = self.archivable(t, lsn)?;
        let point = ReplicaPoint {
            lsn,
            epoch: u32::try_from(position.term).map_err(|_| Error::Exhausted)?,
            digest: position.digest,
        };
        Ok(Some(storage.pack_extension(after, point, bytes, refs)?))
    }
}

impl ReplicaPoint {
    /// Authenticate the original frame before unwrapping it for replay.
    pub(super) fn import(
        self,
        stream: worth_id::AuditStream,
        r: &mut crate::RecoveredRecord,
        clustered: bool,
    ) -> Result<Self, Error> {
        if !clustered {
            return self.next(stream, r);
        }
        let entry = crate::cluster::log::decode(r.payload())?;
        let epoch = r.stamp().epoch().get();
        if entry.term != u64::from(epoch)
            || epoch < self.epoch
            || self.lsn.checked_add(1) != Some(r.lsn().get())
        {
            return Err(Error::ArchiveDiverged);
        }
        let digest = stream.link(
            self.digest,
            r.stamp(),
            crate::wal::CLUSTER_FRAME,
            r.payload(),
        );
        r.payload = entry.payload.to_vec();
        Ok(Self {
            lsn: r.lsn().get(),
            epoch,
            digest,
        })
    }
}
