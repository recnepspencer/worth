//! The signed assignment travels over the worker's private input pipe.
//! Only the jobs routes accept its lease. No application queue retries work.
use crate::{ComputeIntradayVarJob, ComputeVarJob, FundProgram};
use std::sync::mpsc::{sync_channel, Receiver};
use worth_http::WorthHttpRouter;
use worth_jobs::{Error, JobHost};
use worth_query_ops::{HomeWorker, HomeWorkerBuilder};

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
    let worker =
        jobs.serve::<ComputeIntradayVarJob>(HomeWorkerBuilder::new(jobs.home()), move |job| {
            direct
                .try_send(job.frame()?)
                .map_err(|_| Error::InvalidConfig)
        })?;
    let worker = jobs
        .serve::<ComputeVarJob>(worker, move |job| {
            tx.try_send(job.frame()?).map_err(|_| Error::InvalidConfig)
        })?
        .build()?;
    Ok((worker, rx))
}
