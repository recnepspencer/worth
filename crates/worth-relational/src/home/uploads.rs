//! Custody lives in a non-rewinding home row. Parked chunk logs and
//! finished objects share its deadline and the same single-use ticket.

use worth_id::EntityId;
use worth_store::{BlobStore, BlobWriter, LeaseId};
use worth_value::{BlobRef, Timestamp};

use super::Home;
use crate::commit::{unavailable, RootDelta, StagedBlobId};
use crate::lifecycle::{admit, StageBlobOp, WriteRecordsOp};
use crate::rows::{CustodyRow, LoggedWrite, RowKey, Scope, SystemCluster};
use crate::Error;

const DAY_MICROS: i64 = 86_400_000_000;

/// One active writer. Dropping it parks its whole chunks for resume.
pub struct BlobUpload {
    home: Home,
    owner: EntityId,
    id: StagedBlobId,
    writer: BlobWriter,
}

impl BlobUpload {
    pub fn lease(&self) -> StagedBlobId {
        self.id
    }

    pub fn len(&self) -> u64 {
        self.writer.len()
    }

    pub fn is_empty(&self) -> bool {
        self.writer.is_empty()
    }

    /// The only offset safe to acknowledge across a restart.
    pub fn durable_len(&self) -> u64 {
        self.writer.durable_len()
    }

    fn current(&self) -> Result<(), Error> {
        if self.home.now()? >= self.id.expires {
            return Err(unavailable());
        }
        Ok(())
    }

    pub fn push(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.current()?;
        Ok(self.writer.push(bytes)?)
    }

    /// Flushes whole chunks only. A short tail waits for commit.
    pub fn flush(&mut self) -> Result<(), Error> {
        self.current()?;
        Ok(self.writer.flush()?)
    }

    /// Verify at most one resumed chunk toward commit. The caller may
    /// yield between steps. Commit finishes any remaining verification.
    pub fn prepare_commit(&mut self) -> Result<bool, Error> {
        self.current()?;
        Ok(self.writer.prepare_commit()?)
    }

    /// Finishes uploading. Custody remains until attachment, abort or expiry.
    pub fn commit(self) -> Result<StagedBlobId, Error> {
        self.current()?;
        let length = self.writer.len();
        self.writer.publish_staged(|object| {
            let digest = object.to_bytes();
            let blob = BlobRef::new(digest, digest, length);
            self.home
                .change_upload(self.id, self.owner, Change::Finish(blob))
        })?;
        Ok(self.id)
    }

    pub fn abort(self) -> Result<(), Error> {
        self.home.abort_upload(self.owner, self.id)
    }
}

fn custody_delta(key: RowKey, after: Option<crate::rows::Cell>) -> RootDelta {
    RootDelta::Home {
        writes: vec![LoggedWrite::authored(key, after)],
        effects: Vec::new(),
    }
}

enum Change {
    Finish(BlobRef),
    Abort,
}

impl Home {
    pub fn begin_upload(&self, owner: EntityId) -> Result<BlobUpload, Error> {
        let now = self.now()?.unix_micros();
        let ticket = |lease| StagedBlobId {
            home: self.store().home(),
            lease,
            expires: Timestamp::from_unix_micros(now.saturating_add(DAY_MICROS)),
        };
        let staging = admit::<StageBlobOp>(&self.shared.admission)?;
        let _held = self.hold(&staging, crate::lifecycle::Role::PinnedSnapshot)?;
        let pass = admit::<WriteRecordsOp>(&self.shared.admission)?;
        let writer = self.publish_upload(&pass, |lease| {
            let key = ticket(lease).key();
            (
                key,
                custody_delta(key, Some(CustodyRow::Uploading(owner).cell())),
            )
        })?;
        let id = ticket(writer.lease());
        Ok(BlobUpload {
            home: self.clone(),
            owner,
            id,
            writer,
        })
    }

    pub fn upload_offset(&self, owner: EntityId, id: StagedBlobId) -> Result<u64, Error> {
        self.with_upload(owner, id, BlobStore::upload_offset)
    }

    pub fn resume_upload(&self, owner: EntityId, id: StagedBlobId) -> Result<BlobUpload, Error> {
        let writer = self.with_upload(owner, id, BlobStore::resume)?;
        Ok(BlobUpload {
            home: self.clone(),
            owner,
            id,
            writer,
        })
    }

    fn with_upload<T>(
        &self,
        owner: EntityId,
        id: StagedBlobId,
        access: impl FnOnce(&BlobStore, LeaseId) -> Result<T, worth_store::Error>,
    ) -> Result<T, Error> {
        let pass = admit::<StageBlobOp>(&self.shared.admission)?;
        self.check_upload(owner, id)?;
        let result = match access(self.store().blobs(), id.lease) {
            Err(worth_store::Error::LeaseMissing { .. }) => {
                // A finish may have published custody and retired its log
                // since the first read. Resolve the outcome at the new root.
                self.check_upload(owner, id)?;
                return Err(unavailable());
            }
            result => result?,
        };
        pass.recheck(&self.shared.admission)?;
        Ok(result)
    }

    fn check_upload(&self, owner: EntityId, id: StagedBlobId) -> Result<(), Error> {
        let root = self.root()?;
        let row = root.home_rows.get(&id.key())?;
        let fields = row.as_ref().map(|r| r.cell().as_ref());
        match id.held(root.home, owner, self.now()?, fields)? {
            CustodyRow::Uploading(_) => Ok(()),
            CustodyRow::Finished(..) | CustodyRow::Attached(_) => Err(Error::UploadFinished),
        }
    }

    pub fn abort_upload(&self, owner: EntityId, id: StagedBlobId) -> Result<(), Error> {
        self.change_upload(id, owner, Change::Abort)
    }

    fn change_upload(
        &self,
        id: StagedBlobId,
        owner: EntityId,
        change: Change,
    ) -> Result<(), Error> {
        let pass = admit::<WriteRecordsOp>(&self.shared.admission)?;
        self.moved_with(&pass, &[], |root| {
            let key = id.key();
            let row = root.home_rows.get(&key)?;
            let fields = row.as_ref().map(|r| r.cell().as_ref());
            let after = match change {
                Change::Finish(blob) => {
                    let CustodyRow::Uploading(_) =
                        id.held(root.home, owner, self.now()?, fields)?
                    else {
                        return Err(unavailable());
                    };
                    Some(CustodyRow::Finished(owner, blob).cell())
                }
                Change::Abort => {
                    match id.held(root.home, owner, self.now()?, fields)? {
                        CustodyRow::Uploading(_) => self.discard_log(id.lease)?,
                        CustodyRow::Finished(..) => {}
                        CustodyRow::Attached(_) => return Err(unavailable()),
                    }
                    None
                }
            };
            Ok::<_, Error>(custody_delta(key, after))
        })?;
        Ok(())
    }

    fn discard_log(&self, lease: LeaseId) -> Result<(), Error> {
        match self.store().blobs().abort_staged(lease) {
            Ok(()) | Err(worth_store::Error::LeaseMissing { .. }) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    /// Retire at most one batch per maintenance pass. A crashed finish
    /// can leave custody without a log, so log removal is idempotent.
    pub(super) fn expire_uploads(&self) -> Result<bool, Error> {
        const BATCH: usize = 64;
        let pass = admit::<WriteRecordsOp>(&self.shared.admission)?;
        let lanes = self.lanes(&[])?;
        let mut more = false;
        self.publish_home(&pass, lanes, |root| {
            let low = *RowKey::cluster_range(Scope::Home, SystemCluster::BlobCustody.id()).start();
            let high = StagedBlobId {
                home: root.home,
                lease: LeaseId::new(u64::MAX),
                expires: self.now()?,
            }
            .key();
            let full = std::cell::Cell::new(false);
            let mut writes = Vec::new();
            root.home_rows.tree().visit(
                low..=high,
                |_| !full.get(),
                |key, _| {
                    if writes.len() < BATCH {
                        writes.push(LoggedWrite::authored(*key, None));
                    } else {
                        full.set(true);
                    }
                },
            )?;
            more = full.get();
            if writes.is_empty() {
                return Ok::<_, Error>(None);
            }
            for write in &writes {
                self.discard_log(LeaseId::new(write.key.item().slot()))?;
            }
            Ok(Some((
                RootDelta::Home {
                    writes,
                    effects: Vec::new(),
                },
                None,
            )))
        })?
        .into_result()?;
        Ok(more)
    }
}
