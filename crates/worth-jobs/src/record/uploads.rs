//! Attempt custody, resolved in the admitting transaction.
use crate::{kernel, Error, JobRun};
use worth_query_decl::{InlineBytes, WorthBinaryValue};
use worth_query_host::{Derivation, Domain, GovernanceTx, StagedBlobId};
use worth_value::{decode_admitted, encode_column, DecodeBudget};
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "worth.jobs.blob")]
pub struct JobBlob {
    handle: [u8; 32],
}

/// A transport slot. An ordinary upload has one ticket and no directory.
/// A pack has exactly one independently held ticket per directory entry.
#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "worth.jobs.upload")]
pub(crate) struct Upload {
    pub tickets: Vec<StagedBlobId>,
    pub parts: Vec<crate::PartIdentity>,
}

impl Upload {
    pub fn handle(&self) -> Result<JobBlob, Error> {
        Ok(JobBlob {
            handle: Derivation::new(Domain::Effect)
                .fixed(b"worth.jobs.upload\0")
                .fixed(encode_column(self)?.as_bytes())
                .finish(),
        })
    }
}

/// Only the tickets registered by this attempt, read by the admitting draft.
pub struct JobBlobs {
    pub(crate) uploads: Vec<Upload>,
}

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

    pub(crate) fn tickets(&self) -> Vec<StagedBlobId> {
        self.uploads
            .iter()
            .flat_map(|u| u.tickets.iter().copied())
            .collect()
    }

    /// Resolve an ordinary upload. Packed tickets can only be spent together.
    pub fn resolve(&self, blob: JobBlob) -> Result<StagedBlobId, Error> {
        for upload in &self.uploads {
            if upload.parts.is_empty() && upload.handle()? == blob {
                return upload.tickets.first().copied().ok_or(Error::Corrupt);
            }
        }
        Err(Error::LeaseRefused)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Charge {
    pub wire: u64,
    pub parts: u64,
    pub logical: u64,
}

impl JobRun {
    pub(crate) fn reserve_upload(
        &mut self,
        limits: crate::JobLimits,
        charge: Charge,
    ) -> Result<(), Error> {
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

    pub(crate) fn refund_upload(&mut self, generation: u64, charge: Charge) -> Result<(), Error> {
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

    pub(crate) fn release_uploads<P: worth_query_decl::WorthProgram>(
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

    pub(super) fn clear_uploads(&mut self) -> Result<(), Error> {
        self.uploads = InlineBytes::new([])?;
        self.staged_count = 0;
        self.staged_payload = 0;
        self.staged_parts = 0;
        self.staged_bytes = 0;
        Ok(())
    }
}
