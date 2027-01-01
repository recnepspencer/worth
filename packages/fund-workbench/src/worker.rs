//! The signed assignment travels over the worker's private input pipe.
use crate::{ComputeIntradayVarJob, ComputeVarJob, FundProgram};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    mpsc::{channel, Receiver, TryRecvError},
    Arc,
};
use worth_http::WorthHttpRouter;
use worth_jobs::{Error, JobHost};
use worth_query_ops::{HomeWorker, HomeWorkerBuilder};

/// Each receive frees a slot before requesting the next ledger turn.
pub struct VarFrames {
    frames: Receiver<Vec<u8>>,
    pending: Arc<AtomicUsize>,
    wake: Box<dyn Fn() + Send + Sync>,
}
const CAPACITY: usize = 16;
impl VarFrames {
    pub fn try_recv(&self) -> Result<Vec<u8>, TryRecvError> {
        let frame = self.frames.try_recv()?;
        if self.pending.fetch_sub(1, Ordering::AcqRel) == CAPACITY {
            (self.wake)();
        }
        Ok(frame)
    }
}
impl Drop for VarFrames {
    fn drop(&mut self) {
        self.pending.store(CAPACITY, Ordering::Release);
    }
}

/// Forward each returned frame intact to a trusted var_worker subprocess.
/// Expiry and reissue remain with the Home worker, including on pipe loss.
pub fn serve_var(
    jobs: &JobHost<FundProgram>,
    routes: &mut WorthHttpRouter<FundProgram>,
) -> Result<(HomeWorker<'static, FundProgram>, VarFrames), Error> {
    jobs.completions()
        .family::<ComputeVarJob>()?
        .family::<ComputeIntradayVarJob>()?
        .mount(routes)?;
    // One synchronous driver serves both lanes and issues at most one
    // assignment per turn. Capacity is checked before claiming the effect.
    let (tx, frames) = channel();
    let pending = Arc::new(AtomicUsize::new(0));
    let count = pending.clone();
    let send = move |frame| {
        count.fetch_add(1, Ordering::AcqRel);
        tx.send(frame).map_err(|_| Error::WorkerClosed)
    };
    let direct = send.clone();
    let worker = jobs
        .serve::<ComputeIntradayVarJob>(HomeWorkerBuilder::new(jobs.home()), move |job| {
            direct(job.frame()?)
        })?;
    let mut worker = jobs
        .serve::<ComputeVarJob>(worker, move |job| send(job.frame()?))?
        .build()?;
    let slots = pending.clone();
    let wake = worker.effect_capacity(move || slots.load(Ordering::Acquire) < CAPACITY);
    Ok((
        worker,
        VarFrames {
            frames,
            pending,
            wake,
        },
    ))
}
