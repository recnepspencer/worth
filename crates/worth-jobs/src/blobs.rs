//! Metered binary uploads under the current lease.
use crate::JobLimits;
use crate::{Error, JobBlob, JobBlobs, JobDispatch, JobHost, JobLeaseToken, JobProgram, WorthJob};
use std::num::NonZeroU64;
use worth_query_decl::{Declares, Effect, InlineBytes};
use worth_query_host::{CancellationToken, ExecutionBudget, RefusalKind, WorkLedger};
use worth_value::encode_column;

impl<P: JobProgram> JobHost<P> {
    /// Stage binary data outside the bounded completion descriptor. Charges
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
        self.stage_bytes(
            token,
            bytes,
            JobLimits::of::<J>()?,
            J::MAX_BLOB_CHUNK_BYTES,
            None,
        )
    }

    pub(crate) fn stage_bytes(
        &self,
        token: &JobLeaseToken,
        bytes: &[u8],
        limits: JobLimits,
        chunk_limit: usize,
        stop: Option<&CancellationToken>,
    ) -> Result<(JobBlob, WorkLedger), Error> {
        if bytes.is_empty() || bytes.len() > chunk_limit {
            return Err(Error::BodyTooLarge);
        }
        // Reserve through the same tracked record as admission. Two uploads
        // racing for the last slot cannot both start writing. A crash leaves
        // the reservation charged until the attempt is fenced.
        let size = u64::try_from(bytes.len()).map_err(|_| Error::BodyTooLarge)?;
        self.worker_change(token, |run, _| run.reserve_upload(limits, size))?;
        let staged = self.write_blob(token, bytes, chunk_limit, stop);
        if staged.is_err() {
            // A concurrent heartbeat can replace the deadline. Refund only
            // the same generation, even when the old token is now stale.
            self.0.settle(token.job(), |run, _| {
                run.refund_upload(token.attempt(), size)
            })?;
        }
        staged
    }

    fn write_blob(
        &self,
        token: &JobLeaseToken,
        bytes: &[u8],
        chunk_limit: usize,
        stop: Option<&CancellationToken>,
    ) -> Result<(JobBlob, WorkLedger), Error> {
        let session = self
            .home()
            .session(token.agent())?
            .with_purpose(Some(token.purpose()));
        session.branches().switch(token.origin())?;
        let bound = NonZeroU64::new(u64::try_from(chunk_limit).map_err(|_| Error::InvalidConfig)?)
            .ok_or(Error::InvalidConfig)?;
        let job = session.compute_job(
            ExecutionBudget::bounded(bound, bound),
            stop.cloned()
                .unwrap_or_else(|| worth_query_host::CancellationSource::new().token()),
        )?;
        let mut writer = session.blobs().writer()?;
        let ticket = writer.lease();
        let staged = (|| {
            let (_, ledger) = job.run(|ctx| {
                for chunk in bytes.chunks(65536) {
                    ctx.charge(1, u64::try_from(chunk.len()).unwrap_or(u64::MAX))?;
                    writer.push(chunk)?;
                }
                writer.commit()?;
                Ok(())
            })?;
            let blob = JobBlob::of(ticket)?;
            self.worker_change(token, |run, _| {
                if run.cancelling() {
                    return Err(Error::JobEnded);
                }
                let mut tickets = JobBlobs::read(run)?;
                tickets.0.push(ticket);
                run.uploads = InlineBytes::new(encode_column(&tickets.0)?.into_vec())?;
                Ok(())
            })?;
            Ok((blob, ledger))
        })();
        if staged.is_err() {
            // A crash or an unavailable home leaves the ordinary custody
            // deadline as the backstop for an interrupted upload.
            drop(session.blobs().abort_staged(ticket));
        }
        staged
    }
}

/// A slot in one job's ordered input manifest. Possession confers no rights.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(namespace = "worth.jobs.input_blob")]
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
            self.home()
                .open_effect_input(token.effect(), index, token.agent(), token.purpose())
                .map_err(|error| {
                    if matches!(error, worth_query_host::Error::LeaseChanged)
                        || error.kind() == RefusalKind::Authz
                    {
                        Error::LeaseRefused
                    } else {
                        Error::Home(error)
                    }
                })
        };
        let mut reader = open()?;
        let limit = u64::try_from(J::MAX_DOWNLOAD_CHUNK_BYTES.min(crate::MAX_UPLOAD_BYTES))
            .map_err(|_| Error::InvalidConfig)?;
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
        let job = session.compute_job(
            ExecutionBudget::bounded(bound, bound),
            stop.cloned()
                .unwrap_or_else(|| worth_query_host::CancellationSource::new().token()),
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
                        return Err(worth_query_host::Error::LeaseChanged);
                    }
                    rest = rest
                        .get_mut(n..)
                        .ok_or(worth_query_host::Error::LeaseChanged)?;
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
