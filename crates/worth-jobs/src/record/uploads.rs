//! Attempt custody, resolved in the admitting transaction.
use crate::{Error, JobRun};
use worth_query_decl::{InlineBytes, WorthBinaryValue};
use worth_query_host::{Derivation, Domain, GovernanceTx, StagedBlobId};
use worth_value::{decode_admitted, encode_column, DecodeBudget};
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "worth.jobs.blob")]
pub struct JobBlob {
    handle: [u8; 32],
}

impl JobBlob {
    pub(crate) fn of(ticket: StagedBlobId) -> Result<Self, Error> {
        Ok(Self {
            handle: Derivation::new(Domain::Effect)
                .fixed(b"worth.jobs.upload\0")
                .fixed(encode_column(&ticket)?.as_bytes())
                .finish(),
        })
    }
}

/// Only the tickets registered by this attempt, read by the admitting draft.
pub struct JobBlobs(pub(crate) Vec<StagedBlobId>);

impl JobBlobs {
    pub(crate) fn read(run: &JobRun) -> Result<Self, Error> {
        let tickets = run.uploads.as_bytes();
        if tickets.is_empty() {
            return Ok(Self(Vec::new()));
        }
        Ok(Self(decode_admitted(tickets, DecodeBudget::STORED)?))
    }

    /// Resolve a worker descriptor for this draft's `attach_blob`.
    pub fn resolve(&self, blob: JobBlob) -> Result<StagedBlobId, Error> {
        for &ticket in &self.0 {
            if JobBlob::of(ticket)? == blob {
                return Ok(ticket);
            }
        }
        Err(Error::LeaseRefused)
    }
}

impl JobRun {
    pub(crate) fn reserve_upload(
        &mut self,
        limits: crate::JobLimits,
        size: u64,
    ) -> Result<(), Error> {
        if self.cancelling() {
            return Err(Error::JobEnded);
        }
        if self.staged_count >= limits.max_staged_blobs {
            return Err(Error::BodyTooLarge);
        }
        self.staged_bytes = self
            .staged_bytes
            .checked_add(size)
            .filter(|total| *total <= limits.max_staged_bytes)
            .ok_or(Error::BodyTooLarge)?;
        self.staged_count += 1;
        Ok(())
    }

    pub(crate) fn refund_upload(&mut self, generation: u64, size: u64) -> Result<(), Error> {
        if self.state == super::RUNNING && self.attempt == generation && self.fenced < generation {
            self.staged_count = self
                .staged_count
                .checked_sub(1)
                .ok_or(Error::InvalidConfig)?;
            self.staged_bytes = self
                .staged_bytes
                .checked_sub(size)
                .ok_or(Error::InvalidConfig)?;
        }
        Ok(())
    }

    pub(crate) fn release_uploads<P: worth_query_decl::WorthProgram>(
        &mut self,
        d: &mut GovernanceTx<'_, P>,
    ) -> Result<(), Error> {
        if !self.uploads.as_bytes().is_empty() {
            let owner = self.authority()?.agent();
            for ticket in JobBlobs::read(self)?.0 {
                d.release_finished_upload(owner, ticket)?;
            }
        }
        self.clear_uploads()
    }

    pub(super) fn clear_uploads(&mut self) -> Result<(), Error> {
        self.uploads = InlineBytes::new([])?;
        self.staged_count = 0;
        self.staged_bytes = 0;
        Ok(())
    }
}
