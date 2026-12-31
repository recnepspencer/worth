//! The signed assignment travels over the worker's private input pipe.
//! Only the jobs routes accept its lease. No application queue retries work.
use crate::{ComputeIntradayVarJob, ComputeVarJob, FundProgram, Mandate, VarRun};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use worth_http::WorthHttpRouter;
use worth_jobs::{Error, JobHost, JobInput, LeasedJob, WorthJob};
use worth_query_decl::{encode_column, WorthBinaryValue};
use worth_query_host::RawBytes;
use worth_query_ops::{HomeWorker, HomeWorkerBuilder};

#[derive(WorthBinaryValue)]
#[worth(name = "fund.assignment")]
pub struct Assignment {
    pub lease: RawBytes,
    pub question: Mandate,
    pub input: JobInput,
}

fn deliver<J: WorthJob<Answer = VarRun>>(
    to: &SyncSender<Vec<u8>>,
    job: LeasedJob<J>,
) -> Result<(), Error> {
    let [input] = job.blobs.as_slice() else {
        return Err(Error::InvalidConfig);
    };
    let assignment = Assignment {
        lease: RawBytes::try_new(job.lease.as_bytes().to_vec())?,
        question: job.question,
        input: *input,
    };
    let bytes = encode_column(&assignment)?;
    let mut frame = u32::try_from(bytes.as_bytes().len())
        .map_err(|_| Error::BodyTooLarge)?
        .to_be_bytes()
        .to_vec();
    frame.extend(bytes.as_bytes());
    to.try_send(frame).map_err(|_| Error::InvalidConfig)
}

/// Forward each returned frame intact to a trusted var_worker subprocess.
/// Expiry and reissue remain with the Home worker, including on pipe loss.
pub fn serve_var(
    jobs: &JobHost<FundProgram>,
    routes: &mut WorthHttpRouter<FundProgram>,
) -> Result<(HomeWorker<'static, FundProgram>, Receiver<Vec<u8>>), Error> {
    jobs.completions()
        .family::<ComputeVarJob>()?
        .family::<ComputeIntradayVarJob>()?
        .mount(routes)?;
    let (tx, rx) = sync_channel(16);
    let direct = tx.clone();
    let worker = jobs
        .serve::<ComputeIntradayVarJob>(HomeWorkerBuilder::new(jobs.home()), move |job| {
            deliver(&direct, job)
        })?;
    let worker = jobs
        .serve::<ComputeVarJob>(worker, move |job| deliver(&tx, job))?
        .build()?;
    Ok((worker, rx))
}
