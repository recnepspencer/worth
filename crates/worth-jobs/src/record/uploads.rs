//! Attempt custody, resolved in the admitting transaction.
use super::{RunControl, RunState};
use crate::uploads::JobBlobs;
use crate::{kernel, Error, JobRun};
use worth_query_decl::InlineBytes;
use worth_query_host::GovernanceTx;
use worth_query_ops::OpsGovernanceTxExt;
use worth_value::{decode_admitted, DecodeBudget};

impl JobBlobs {
    pub(crate) fn read(run: &JobRun) -> Result<Self, Error> {
        let bytes = run.uploads.as_bytes();
        let uploads = if bytes.is_empty() {
            Vec::new()
        } else {
            decode_admitted(bytes, DecodeBudget::STORED)?
        };
        Ok(Self { uploads })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Charge {
    pub wire: u64,
    pub parts: u64,
    pub logical: u64,
}

pub(crate) trait RunUploads: Sized {
    fn reserve_upload(&mut self, limits: crate::JobLimits, charge: Charge) -> Result<(), Error>;
    fn refund_upload(&mut self, generation: u64, charge: Charge) -> Result<(), Error>;
    fn release_uploads<P: worth_query_decl::WorthProgram>(
        &mut self,
        d: &mut GovernanceTx<'_, P>,
    ) -> Result<(), Error>;
    fn clear_uploads(&mut self) -> Result<(), Error>;
}

impl RunUploads for JobRun {
    fn reserve_upload(&mut self, limits: crate::JobLimits, charge: Charge) -> Result<(), Error> {
        if self.cancelling() {
            return Err(Error::JobEnded);
        }
        if self.staged_count >= limits.max_staged_blobs {
            return Err(Error::BodyTooLarge);
        }
        let wire = kernel::reserve(self.staged_bytes, charge.wire, limits.max_staged_bytes)
            .ok_or(Error::BodyTooLarge)?;
        if let Some(family) = limits.family {
            let parts = kernel::reserve(self.staged_parts, charge.parts, family.max_parts)
                .ok_or(Error::FamilyTooLarge)?;
            self.staged_payload =
                kernel::reserve(self.staged_payload, charge.logical, family.max_bytes)
                    .ok_or(Error::FamilyTooLarge)?;
            self.staged_parts = parts;
        }
        self.staged_bytes = wire;
        self.staged_count += 1;
        Ok(())
    }

    fn refund_upload(&mut self, generation: u64, charge: Charge) -> Result<(), Error> {
        if self.state == super::RUNNING && self.attempt == generation && self.fenced < generation {
            self.staged_parts = self
                .staged_parts
                .checked_sub(charge.parts)
                .ok_or(Error::Corrupt)?;
            self.staged_payload = self
                .staged_payload
                .checked_sub(charge.logical)
                .ok_or(Error::Corrupt)?;
            self.staged_count = self
                .staged_count
                .checked_sub(1)
                .ok_or(Error::InvalidConfig)?;
            self.staged_bytes = self
                .staged_bytes
                .checked_sub(charge.wire)
                .ok_or(Error::InvalidConfig)?;
        }
        Ok(())
    }

    fn release_uploads<P: worth_query_decl::WorthProgram>(
        &mut self,
        d: &mut GovernanceTx<'_, P>,
    ) -> Result<(), Error> {
        if !self.uploads.as_bytes().is_empty() {
            let owner = self.authority()?.agent();
            for ticket in JobBlobs::read(self)?.tickets() {
                d.release_finished_upload(owner, ticket)?;
            }
        }
        self.clear_uploads()
    }

    fn clear_uploads(&mut self) -> Result<(), Error> {
        self.uploads = InlineBytes::new([])?;
        self.staged_count = 0;
        self.staged_payload = 0;
        self.staged_parts = 0;
        self.staged_bytes = 0;
        Ok(())
    }
}
