//! One checkpoint grammar for audit, voter snapshots and read copies.
use super::Home;
use crate::{
    home::{backup::durable_main, blob_gc::Reachability, checkpoint},
    pages::{transplant, write_body},
    Error,
};
use std::collections::BTreeMap;
use worth_store::{BackupArchive, BackupCut, BackupReceipt, BackupRequest, ReplicaTransfer};

impl Home {
    pub(in crate::home) fn export_voter(
        &self,
        dst: &mut BackupArchive,
        request: BackupRequest,
        release: [u8; 32],
    ) -> Result<BackupReceipt, Error> {
        self.confirm_applied(self.leader()?)?;
        let _checkpoint = self.checkpoint_guard()?;
        let leader = self.leader()?;
        let genesis = leader.storage().0.genesis()?;
        if request.deployment != genesis.cluster_id || release != genesis.release {
            return Err(worth_store::Error::ArchiveDiverged.into());
        }
        let (point, base, clock) = {
            let writer = self.writer()?;
            let point = leader.point()?;
            if self.applied()? != point.lsn {
                return Err(Error::HomeClosed);
            }
            (
                point,
                writer.root.clone(),
                self.shared.latest.load(super::Ordering::Acquire),
            )
        };
        let cut = BackupCut {
            home: base.home,
            lineage: genesis.lineage,
            release,
            declarations: self.shared.declarations.binding.1,
            generation: point.lsn,
            through: point.lsn,
            epoch: u32::try_from(point.term).map_err(|_| Error::HomeClosed)?,
            incarnation: base.incarnation.get(),
            authority_floor: clock,
            main: durable_main(&base)?,
        };
        let (body, links) = checkpoint::flush(&base, clock, self.shared.declarations, None)?;
        let pages = self.store().pages();
        let root = write_body(pages, &body, &links)?;
        let mut parts = dst.begin(request)?;
        let top = transplant(pages, root, &mut BTreeMap::new(), |body, links| {
            Ok(parts.page(body, links)?)
        })?;
        let refs = Reachability::backup(&base)?
            .retained
            .ok_or(Error::Poisoned)?;
        for (id, size) in refs {
            let reader = self.store().blobs().reader(id)?;
            if reader.len() != size {
                return Err(Error::Corrupt("retained blob length"));
            }
            parts.blob(reader)?;
        }
        leader.check()?;
        Ok(parts.finish_voter(cut, top, point)?)
    }
    pub(in crate::home) fn checkpoint_voter(&self) -> Result<u64, Error> {
        let leader = self.leader()?;
        let (voter, t) = leader.storage();
        let genesis = voter.genesis()?;
        let request = BackupRequest {
            deployment: genesis.cluster_id,
            attempt: leader.point()?.digest,
            limits: ReplicaTransfer::limits(),
        };
        let image = ReplicaTransfer::base(request, |dst, request| {
            self.export_voter(dst, request, genesis.release)
        })?;
        let point = leader.point()?;
        if point.digest != image.point().prefix_digest() {
            return Err(Error::HomeClosed);
        }
        let _readers = self.voter_readers()?;
        voter.checkpoint(t, point, &image.into_bytes())?;
        Ok(point.lsn)
    }
}
