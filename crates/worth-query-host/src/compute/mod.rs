//! Managed compute: a long job over one pinned snapshot, metered and
//! cancellable through `worth_exec::Work`, that checkpoints its progress
//! as a blob the home records under the job's key, so a restarted job
//! resumes from its last checkpoint instead of from scratch. The key binds
//! the principal, the branch and what the principal's view discloses, so
//! a checkpoint is never resumed by a reader who could not have computed
//! it.

use std::sync::Arc;

use worth_exec::{
    issue_root_work, CancellationSource, ChargedBytes, ExecutionBudget, Work, WorkLedger,
};
use worth_home::RecordChange;
use worth_id::{Derivation, Domain};
use worth_store::BlobId;
use worth_value::BlobRef;

use crate::home::Core;
use crate::lifecycle::FrontDoorOp;
use crate::read::PinnedSnapshot;
use crate::session::Session;
use crate::Error;

/// An owned, cancel-only capability for the caller launching a job.
/// Clones stop the same job, including all its ordered children.
#[derive(Clone)]
pub struct CancelHandle(CancellationSource);

impl CancelHandle {
    pub fn cancel(&self) {
        self.0.cancel();
    }
}

/// A job over one snapshot.
pub struct ManagedComputeJob<P> {
    core: Arc<Core>,
    snapshot: PinnedSnapshot<P>,
    key: [u8; 32],
    /// The caller's budget narrowed to the home's operator ceiling.
    budget: ExecutionBudget,
    cancel: CancellationSource,
}

/// What a running job reaches: its snapshot, its meter and its
/// checkpoints.
pub struct JobContext<'j, P> {
    job: &'j ManagedComputeJob<P>,
    work: Work,
    resumed: Option<Vec<u8>>,
}

/// The checkpoint key of job `name` over `snapshot`: its principal, its
/// branch, the commit it reads, the authority deciding what it may see,
/// and the name.
fn job_key<P>(snapshot: &PinnedSnapshot<P>, name: &str) -> Result<[u8; 32], Error> {
    Ok(Derivation::new(Domain::ComputeJob)
        .fixed(&snapshot.principal().to_le_bytes())
        .u64(snapshot.branch().get())
        .fixed(&snapshot.commit().to_bytes())
        .fixed(&snapshot.disclosure_fingerprint()?.bytes())
        .framed(name.as_bytes())
        .finish())
}

impl<P> Session<P> {
    /// A job named `name` over the session's head now, within `budget`
    /// narrowed to the home's [`max_job_budget`](crate::HomeConfig::max_job_budget).
    pub fn compute_job(
        &self,
        name: &str,
        budget: ExecutionBudget,
    ) -> Result<ManagedComputeJob<P>, Error> {
        self.core.admit(FrontDoorOp::Compute)?;
        let snapshot = self.pin()?;
        let key = job_key(&snapshot, name)?;
        Ok(ManagedComputeJob {
            core: self.core.clone(),
            snapshot,
            key,
            budget: budget.narrow(self.core.config.max_job_budget),
            cancel: CancellationSource::new(),
        })
    }
}

impl<P> ManagedComputeJob<P> {
    /// Take this handle before launching the job to stop it from any thread.
    pub fn cancellation(&self) -> CancelHandle {
        CancelHandle(self.cancel.clone())
    }

    /// Runs `job`, handing it the last checkpoint of a previous run.
    /// Answers its result with the work it was charged, the resumed bytes
    /// included. Once the job was cancelled or passed its budget, the run
    /// refuses with that stop, even when `job` carried on past it.
    pub fn run<R>(
        &self,
        job: impl FnOnce(&mut JobContext<'_, P>) -> Result<R, Error>,
    ) -> Result<(R, WorkLedger), Error> {
        self.core.admit(FrontDoorOp::Compute)?;
        let checkpoint = self.checkpointed()?;
        let work = issue_root_work(self.core.config.workers, self.budget, self.cancel.token())
            .reporting(&self.core.lowered.settlement.helpers);
        // The run holds the resumed bytes throughout: one past the byte
        // ceiling is refused before any of it is read.
        let resumed = match checkpoint {
            Some(blob) => {
                work.charge(0, ChargedBytes::new(blob.length()))?;
                let id = BlobId::from_bytes(blob.chunk_root());
                Some(self.core.rel.blobs().read_all(id)?)
            }
            None => None,
        };
        let mut context = JobContext {
            job: self,
            work,
            resumed,
        };
        let answer = job(&mut context);
        context.check_stop()?;
        Ok((answer?, context.work.ledger()))
    }

    /// The job's last checkpoint, if it made one.
    pub fn checkpointed(&self) -> Result<Option<BlobRef>, Error> {
        self.core.admit(FrontDoorOp::Compute)?;
        Ok(self
            .core
            .rel
            .home_records()?
            .compute_checkpoint(&self.key)?)
    }

    /// Forgets the job's checkpoint once its result is kept.
    pub fn finish(&self) -> Result<(), Error> {
        self.core.admit(FrontDoorOp::Compute)?;
        self.core
            .rel
            .change_records(RecordChange::RemoveCheckpoint { job: self.key })?;
        Ok(())
    }
}

impl<P> JobContext<'_, P> {
    /// Borrow this run's cancellation token, worker lease and budget together.
    /// Finish ordered work before saving its settled result with [Self::checkpoint].
    pub fn work(&self) -> &Work {
        &self.work
    }

    /// The snapshot the job reads; it never moves under the job.
    pub fn snapshot(&self) -> &PinnedSnapshot<P> {
        &self.job.snapshot
    }

    /// The previous run's last checkpoint, when this run resumes one.
    pub fn resumed(&self) -> Option<&[u8]> {
        self.resumed.as_deref()
    }

    /// Fails when the job was cancelled or passed its budget, even if the
    /// refused charge was ignored: either stop ends the job.
    pub fn check_stop(&self) -> Result<(), Error> {
        self.work.checkpoint()?;
        self.work.exceeded().map_or(Ok(()), |stop| Err(stop.into()))
    }

    /// Charges `units` of work and `bytes` of memory to the job's budget.
    pub fn charge(&self, units: u64, bytes: u64) -> Result<(), Error> {
        Ok(self.work.charge(units, ChargedBytes::new(bytes))?)
    }

    /// Durably records `state` as the job's progress.
    pub fn checkpoint(&mut self, state: &[u8]) -> Result<BlobRef, Error> {
        self.check_stop()?;
        let core = &self.job.core;
        core.admit(FrontDoorOp::Compute)?;
        let mut writer = core.rel.stage_blob()?;
        writer.push(state)?;
        let pin = writer.commit_pinned()?;
        let id = pin.id();
        let blob = BlobRef::new(
            id.to_bytes(),
            id.to_bytes(),
            worth_id::usize_to_u64(state.len()),
        );
        core.rel.change_records(RecordChange::PutCheckpoint {
            job: self.job.key,
            state: blob,
        })?;
        Ok(blob)
    }
}
