//! Metered binary uploads under the current lease.
use crate::{
    Error, JobBlob, JobBlobs, JobDispatch, JobHost, JobLeaseToken, JobProgram, JobRun, WorthJob,
    MAX_UPLOAD_BYTES,
};
use std::num::NonZeroU64;
use worth_query_decl::{Declares, Effect, InlineBytes};
use worth_query_host::{CancellationToken, ExecutionBudget, WorkLedger};
use worth_value::encode_column;
const MAX_TICKETS: usize = 16;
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
        self.stage_bytes(token, bytes, J::MAX_BLOB_BYTES, None)
    }

    pub(crate) fn stage_bytes(
        &self,
        token: &JobLeaseToken,
        bytes: &[u8],
        limit: usize,
        stop: Option<&CancellationToken>,
    ) -> Result<(JobBlob, WorkLedger), Error> {
        if bytes.is_empty() || bytes.len() > limit.min(MAX_UPLOAD_BYTES) {
            return Err(Error::BodyTooLarge);
        }
        let available = |run: &JobRun| {
            if run.cancelling() {
                return Err(Error::JobEnded);
            }
            let tickets = JobBlobs::read(run)?;
            if tickets.0.len() >= MAX_TICKETS {
                return Err(Error::BodyTooLarge);
            }
            Ok(tickets)
        };
        self.worker_change(token, |run, _| available(run).map(drop))?;
        let session = self
            .home()
            .session(token.agent())?
            .with_purpose(Some(token.purpose()));
        session.branches().switch(token.origin())?;
        let bound = NonZeroU64::new(u64::try_from(limit).map_err(|_| Error::InvalidConfig)?)
            .ok_or(Error::InvalidConfig)?;
        let job =
            session.compute_job("worth.jobs.upload", ExecutionBudget::bounded(bound, bound))?;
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
                let mut tickets = available(run)?;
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
