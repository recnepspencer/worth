//! Publication of fresh checkpoints under the enrolled role. The allocator
//! is live only during a validated import and has no blob or WAL mutation.
use super::*;
pub struct ReplicaPages(std::sync::Weak<PagedNodeStore>);
impl ReplicaPages {
    pub fn write(&self, bytes: &[u8], links: &[PageRef]) -> Result<PageRef, Error> {
        self.0
            .upgrade()
            .ok_or(Error::ReplicaRole)?
            .write(bytes, links)
    }
}
impl ReplicaStore {
    pub(super) fn compact<T, E: From<Error>>(
        &mut self,
        candidate: &T,
        flush: impl FnOnce(&T, ReplicaPages) -> Result<PageRef, E>,
    ) -> Result<(), E> {
        if self.state.durable.lsn - self.state.base.lsn < 4096 {
            return Ok(());
        }
        let pages = Arc::new(self.pages.clone());
        let top = flush(candidate, ReplicaPages(Arc::downgrade(&pages)))?;
        drop(pages);
        self.blobs.persist_index()?;
        self.replace_checkpoint(
            top,
            ReplicaEnrollment {
                base: self.state.durable,
                ..self.state
            },
            self.manifest
                .checkpoint_generation
                .checked_add(1)
                .ok_or(Error::Exhausted)?,
        )?;
        Ok(())
    }
    pub fn stage(&self, stage: &mut ReplicaStage, bytes: &[u8]) -> Result<(), Error> {
        if self.state.role == Role::Quarantined {
            return Err(Error::ReplicaRole);
        }
        stage.push(bytes, &self.blobs)
    }
    pub fn verify_blob(&self, id: crate::BlobId, len: u64) -> Result<(), Error> {
        if self.blobs.reader(id)?.len() != len {
            return Err(Error::ArchiveDiverged);
        }
        self.blobs.verify_object(id)
    }
    pub fn install<E: From<Error>>(
        &mut self,
        stage: ReplicaStage,
        bytes: &[u8],
        token: [u8; 32],
        inspect: impl FnOnce(&VerifiedChain) -> Result<(), E>,
    ) -> Result<(), E> {
        if let Some((chain, point)) = self.base(stage, bytes)? {
            inspect(&chain)?;
            self.install_checked(chain, point, token)?;
        }
        Ok(())
    }
    fn base(
        &mut self,
        stage: ReplicaStage,
        bytes: &[u8],
    ) -> Result<Option<(VerifiedChain, ReplicaPoint)>, Error> {
        let (kind, input) = transfer::open(bytes)?;
        if kind != transfer::BASE || self.state.role == Role::Quarantined {
            return Err(Error::ReplicaRole);
        }
        let (chain, point) = stage.unpack(input)?;
        let base = chain.base();
        let receipt = base.receipt();
        let cut = receipt.cut;
        if cut.home != self.manifest.home
            || cut.lineage != self.state.binding.lineage
            || cut.release != self.state.binding.release
            || cut.through == 0
        {
            return Err(Error::ReplicaRole);
        }
        if self.state.role == Role::Retired {
            if point.lsn < self.state.durable.lsn || point.epoch < self.state.durable.epoch {
                return Err(Error::ArchiveDiverged);
            }
        } else if self.point().is_some() {
            if self.state.base == point {
                return Ok(None);
            }
            return Err(self.diverged()?);
        }
        self.received = Some(point);
        Ok(Some((chain, point)))
    }
    fn install_checked(
        &mut self,
        chain: VerifiedChain,
        point: ReplicaPoint,
        token: [u8; 32],
    ) -> Result<(), Error> {
        let base = chain.base();
        let cut = base.receipt().cut;
        for &id in base.blobs().keys() {
            let mut writer = self.blobs.writer()?;
            chain
                .blobs()
                .reader(id)?
                .visit_chunks(|bytes| writer.push(bytes))?;
            if writer.commit()? != id {
                return Err(Error::ArchiveDiverged);
            }
        }
        let _pins = self.blobs.pin_charges(base.blobs())?;
        self.blobs.persist_index()?;
        let top = base.rehydrate(&self.pages, ReplicaTransfer::limits())?;
        let state = ReplicaEnrollment {
            base: point,
            durable: point,
            token,
            role: Role::Replica,
            prepared: None,
            ..self.state
        };
        self.replace_checkpoint(top, state, cut.generation)
    }
    // Switch to fresh page and WAL generations together. Never overwrite a
    // generation reachable by the old manifest or a pinned read.
    pub(super) fn replace_checkpoint(
        &mut self,
        top: PageRef,
        state: ReplicaEnrollment,
        generation: u64,
    ) -> Result<(), Error> {
        let previous = self.manifest.page_index;
        let index = previous.checked_add(1).ok_or(Error::Exhausted)?;
        let first = self
            .wal
            .as_ref()
            .map(WalLog::after_active)
            .transpose()?
            .unwrap_or(1);
        self.pages.checkpoint(&[top], index)?;
        let old = self.manifest.clone();
        self.manifest.roots = vec![top];
        self.manifest.page_index = index;
        self.manifest.checkpoint_generation = generation;
        self.manifest.checkpoint_lsn = state.base.lsn;
        self.manifest.recovery_cut = state.base.lsn;
        self.manifest.wal_first_segment = first;
        if let Err(e) = self.publish(state) {
            self.manifest = old;
            self.pages.abandoned();
            return Err(e);
        }
        self.pages.published(previous)?;
        self.restart()?;
        Ok(())
    }
}
