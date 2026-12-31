//! Metered binary uploads under the current lease.
use crate::family::Pack;
use crate::record::uploads::Charge;
use crate::record::uploads::RunUploads;
use crate::record::RunControl;
use crate::uploads::{JobBlob, JobBlobs, Upload};
use crate::JobLimits;
use crate::{Error, JobDispatch, JobHost, JobLeaseToken, JobProgram, WorthJob};
use std::num::NonZeroU64;
use worth_query_decl::lowering::{Declares, Effect};
use worth_query_decl::InlineBytes;
use worth_query_host::{CancellationToken, ExecutionBudget, RefusalKind, WorkLedger};
use worth_query_ops::{OpsHome, PinnedSnapshotOpsExt};
use worth_value::encode_column;

impl<P: JobProgram> JobHost<P> {
    /// Stage a pack of the answer's parts outside the bounded completion
    /// descriptor. Charges
    /// one unit per 64 KiB and the entire payload to the home's job budget.
    pub fn upload<J: WorthJob>(
        &self,
        token: &JobLeaseToken,
        bytes: &[u8],
    ) -> Result<(JobBlob, WorkLedger), Error>
    where
        P: Declares<Effect, JobDispatch<J>>,
    {
        if token.kind() != (J::DESTINATION, J::OPERATION) || token.purpose() != J::PURPOSE {
            return Err(Error::LeaseRefused);
        }
        self.stage_bytes(token, bytes, JobLimits::of::<P, J>()?, None)
    }

    pub(crate) fn stage_bytes(
        &self,
        token: &JobLeaseToken,
        bytes: &[u8],
        limits: JobLimits,
        stop: Option<&CancellationToken>,
    ) -> Result<(JobBlob, WorkLedger), Error> {
        if token.family_limits() != limits.family {
            return Err(Error::LeaseRefused);
        }
        // Nothing but a part of the answer is ever uploaded.
        let family = limits.family.ok_or(Error::BodyTooLarge)?;
        if bytes.is_empty() || bytes.len() > limits.max_upload_bytes {
            return Err(Error::BodyTooLarge);
        }
        let ceiling = u64::try_from(limits.max_upload_bytes).map_err(|_| Error::InvalidConfig)?;
        let pack = Pack::parse(bytes, ceiling, family)?;
        // Reserve through the same tracked record as admission. Two uploads
        // racing for the last slot cannot both start writing. A crash leaves
        // the reservation charged until the attempt is fenced.
        let charge = Charge {
            wire: u64::try_from(bytes.len()).map_err(|_| Error::BodyTooLarge)?,
            parts: u64::try_from(pack.parts.len()).map_err(|_| Error::FamilyTooLarge)?,
            logical: pack.logical,
        };
        self.worker_change(token, |run, _| run.reserve_upload(limits, charge))?;
        let staged = self.write_upload(token, pack, ceiling, stop);
        if staged.is_err() {
            // A concurrent heartbeat can replace the deadline. Refund only
            // the same generation, even when the old token is now stale.
            self.0.settle(token.job(), |run, _| {
                run.refund_upload(token.attempt(), charge)
            })?;
        }
        staged
    }

    fn write_upload(
        &self,
        token: &JobLeaseToken,
        pack: Pack<'_>,
        ceiling: u64,
        stop: Option<&CancellationToken>,
    ) -> Result<(JobBlob, WorkLedger), Error> {
        let session = self
            .home()
            .session(token.agent())?
            .with_purpose(Some(token.purpose()));
        session.branches().switch(token.origin())?;
        let bound = NonZeroU64::new(ceiling).ok_or(Error::InvalidConfig)?;
        let job = session.pin()?.compute_job(
            ExecutionBudget::bounded(bound, bound),
            stop.cloned()
                .unwrap_or_else(|| worth_query_ops::CancellationSource::new().token()),
        )?;
        let mut upload = Upload {
            parts: pack.parts,
            tickets: Vec::new(),
        };
        let staged = (|| {
            let (verified, ledger) = job.run(|ctx| {
                for (i, payload) in pack.payloads.iter().enumerate() {
                    let size = u64::try_from(payload.len()).unwrap_or(u64::MAX);
                    ctx.charge(size.div_ceil(65536), size)?;
                    if let Some(part) = upload.parts.get(i)
                        && crate::family::content(payload).ok() != Some(part.digest)
                    {
                        return Ok(false);
                    }
                    let mut writer = session.upload_blob()?;
                    upload.tickets.push(writer.lease());
                    for chunk in payload.chunks(65536) {
                        ctx.check_stop()?;
                        writer.push(chunk)?;
                    }
                    writer.commit()?;
                }
                Ok(true)
            })?;
            if !verified {
                return Err(Error::PartsMismatch);
            }
            let blob = upload.handle()?;
            self.worker_change(token, |run, _| {
                if run.cancelling() {
                    return Err(Error::JobEnded);
                }
                let mut tickets = JobBlobs::read(run)?;
                tickets.uploads.push(upload.clone());
                run.uploads = InlineBytes::new(encode_column(&tickets.uploads)?.into_vec())?;
                Ok(())
            })?;
            Ok((blob, ledger))
        })();
        if staged.is_err() {
            // On a crash or unavailable Home the normal custody deadline applies.
            for ticket in upload.tickets {
                drop(worth_query_host::BlobUpload::abort_staged(&session, ticket));
            }
        }
        staged
    }
}

/// The most one download returns. A larger blob is read in ranges.
pub const MAX_DOWNLOAD_BYTES: u64 = 1 << 20;

/// One blob of a job's question, by its place there. Possession confers no rights.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "worth.jobs.input_blob")]
pub struct JobInput {
    pub job: [u8; 32],
    pub index: u64,
}

impl<P: JobProgram> JobHost<P> {
    /// Read up to `length` verified bytes, returning a short chunk at EOF.
    pub fn download<J: WorthJob>(
        &self,
        token: &JobLeaseToken,
        input: JobInput,
        offset: u64,
        length: u64,
    ) -> Result<(Vec<u8>, WorkLedger), Error>
    where
        P: Declares<Effect, JobDispatch<J>>,
    {
        self.download_range::<J>(token, input, offset, length, None)
    }

    pub(crate) fn download_range<J: WorthJob>(
        &self,
        token: &JobLeaseToken,
        input: JobInput,
        offset: u64,
        length: u64,
        stop: Option<&CancellationToken>,
    ) -> Result<(Vec<u8>, WorkLedger), Error> {
        use std::io::{Seek, SeekFrom};
        if token.kind() != (J::DESTINATION, J::OPERATION)
            || token.purpose() != J::PURPOSE
            || input.job != token.job().to_bytes()
        {
            return Err(Error::LeaseRefused);
        }
        let index = usize::try_from(input.index).map_err(|_| Error::LeaseRefused)?;
        let check = || {
            self.worker_change(token, |run, _| {
                if run.cancelling() {
                    return Err(Error::JobEnded);
                }
                Ok(())
            })
        };
        check()?;
        let open = || {
            OpsHome::new(self.home())
                .open_effect_input(token.effect(), index, token.agent(), token.purpose())
                .map_err(|error| {
                    if error.code() == "REL_LEASE_CHANGED" || error.kind() == RefusalKind::Authz {
                        Error::LeaseRefused
                    } else {
                        Error::Home(error)
                    }
                })
        };
        let mut reader = open()?;
        let limit = MAX_DOWNLOAD_BYTES;
        if length == 0 || length > limit || offset > reader.len() {
            return Err(Error::BodyTooLarge);
        }
        let count = length.min(reader.len() - offset);
        let bound = NonZeroU64::new(limit).ok_or(Error::InvalidConfig)?;
        let session = self
            .home()
            .session(token.agent())?
            .with_purpose(Some(token.purpose()));
        session.branches().switch(token.origin())?;
        let job = session.pin()?.compute_job(
            ExecutionBudget::bounded(bound, bound),
            stop.cloned()
                .unwrap_or_else(|| worth_query_ops::CancellationSource::new().token()),
        )?;
        reader
            .seek(SeekFrom::Start(offset))
            .map_err(|_| Error::Corrupt)?;
        let size = usize::try_from(count).map_err(|_| Error::BodyTooLarge)?;
        let result = job.run(|ctx| {
            ctx.charge(count.div_ceil(65536).max(1), count)?;
            let mut bytes = vec![0; size];
            for chunk in bytes.chunks_mut(65536) {
                ctx.check_stop()?;
                let mut rest = chunk;
                while !rest.is_empty() {
                    let n = reader.read_some(rest)?;
                    if n == 0 {
                        return Err(worth_query_host::Error::lease_changed());
                    }
                    rest = rest
                        .get_mut(n..)
                        .ok_or_else(worth_query_host::Error::lease_changed)?;
                }
            }
            Ok(bytes)
        })?;
        // Keep the answer private through a fresh disclosure and lease fence.
        drop(open()?);
        check()?;
        Ok(result)
    }
}
