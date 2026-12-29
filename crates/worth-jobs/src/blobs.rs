//! Metered binary uploads under the current lease.
use crate::job::UploadLimits;
use crate::{Error, JobBlob, JobBlobs, JobDispatch, JobHost, JobLeaseToken, JobProgram, WorthJob};
use std::num::NonZeroU64;
use worth_query_decl::{Declares, Effect, InlineBytes};
use worth_query_host::{CancellationToken, ExecutionBudget, WorkLedger};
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
        self.stage_bytes(token, bytes, UploadLimits::of::<J>()?, None)
    }

    pub(crate) fn stage_bytes(
        &self,
        token: &JobLeaseToken,
        bytes: &[u8],
        limits: UploadLimits,
        stop: Option<&CancellationToken>,
    ) -> Result<(JobBlob, WorkLedger), Error> {
        if bytes.is_empty() || bytes.len() > limits.chunk {
            return Err(Error::BodyTooLarge);
        }
        // Reserve through the same tracked record as admission. Two uploads
        // racing for the last slot cannot both start writing. A crash leaves
        // the reservation charged until the attempt is fenced.
        let size = u64::try_from(bytes.len()).map_err(|_| Error::BodyTooLarge)?;
        self.worker_change(token, |run, _| run.reserve_upload(limits, size))?;
        let staged = self.write_blob(token, bytes, limits, stop);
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
        limits: UploadLimits,
        stop: Option<&CancellationToken>,
    ) -> Result<(JobBlob, WorkLedger), Error> {
        let session = self
            .home()
            .session(token.agent())?
            .with_purpose(Some(token.purpose()));
        session.branches().switch(token.origin())?;
        let bound = NonZeroU64::new(u64::try_from(limits.chunk).map_err(|_| Error::InvalidConfig)?)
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
                    if stop.is_some_and(CancellationToken::is_cancelled) {
                        return Err(worth_query_host::Error::LeaseChanged);
                    }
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
