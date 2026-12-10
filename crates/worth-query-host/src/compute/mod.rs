//! Managed compute: a long job over one pinned snapshot, metered and
//! cancellable through `worth_exec::Work`, that checkpoints its progress
//! as a blob the home records under the job's key, so a restarted job
//! resumes from its last checkpoint instead of from scratch. The key binds
//! the principal, the branch and what the principal's view discloses, so
//! a checkpoint is never resumed by a reader who could not have computed
//! it.

use std::sync::Arc;

use worth_exec::{CancellationSource, ChargedBytes, ExecutionBudget, Work, WorkLedger};
use worth_store::BlobId;
use worth_value::{BlobRef, Value};

use crate::home::Core;
use crate::read::PinnedSnapshot;
use crate::session::Session;
use crate::Error;

/// A job over one snapshot.
pub struct ManagedComputeJob<P> {
    core: Arc<Core>,
    snapshot: PinnedSnapshot<P>,
    key: [u8; 32],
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

/// The record space of job checkpoints.
const CHECKPOINTS: &str = "worth.host.compute-checkpoint";

/// The checkpoint key of job `name` over `snapshot`: its principal, its
/// branch, what its view discloses and the name.
fn job_key<P>(snapshot: &PinnedSnapshot<P>, name: &str) -> Result<[u8; 32], Error> {
    let mut hash = blake3::Hasher::new_derive_key("worth.host.compute-job.v2");
    hash.update(&snapshot.principal().to_le_bytes());
    hash.update(&snapshot.branch().get().to_le_bytes());
    hash.update(&snapshot.disclosure_fingerprint()?.bytes());
    hash.update(name.as_bytes());
    Ok(*hash.finalize().as_bytes())
}

impl<P> Session<P> {
    /// A job named `name` over the session's head now, within `budget`.
    pub fn compute_job(
        &self,
        name: &str,
        budget: ExecutionBudget,
    ) -> Result<ManagedComputeJob<P>, Error> {
        self.core.admit()?;
        let snapshot = crate::read::ReadAccess::pin(self)?;
        let key = job_key(&snapshot, name)?;
        Ok(ManagedComputeJob {
            core: self.core.clone(),
            snapshot,
            key,
            budget,
            cancel: CancellationSource::new(),
        })
    }
}

impl<P> ManagedComputeJob<P> {
    /// Cancels the job at its next stop check, from any thread.
    pub fn cancellation(&self) -> &CancellationSource {
        &self.cancel
    }

    /// Runs `job`, handing it the last checkpoint of a previous run.
    /// Answers its result with the work it was charged.
    pub fn run<R>(
        &self,
        job: impl FnOnce(&mut JobContext<'_, P>) -> Result<R, Error>,
    ) -> Result<(R, WorkLedger), Error> {
        self.core.admit()?;
        let resumed = self
            .checkpointed()?
            .map(|blob| {
                self.core
                    .rel
                    .store()
                    .blobs()
                    .read_all(BlobId::from_bytes(blob.chunk_root()))
            })
            .transpose()?;
        let work = Work::new(self.core.config.workers, self.budget, self.cancel.token());
        let mut context = JobContext {
            job: self,
            work,
            resumed,
        };
        let answer = job(&mut context)?;
        context.work.check_stop()?;
        Ok((answer, context.work.ledger()))
    }

    /// The job's last checkpoint, if it made one.
    pub fn checkpointed(&self) -> Result<Option<BlobRef>, Error> {
        self.core.admit()?;
        Ok(match self.core.record(CHECKPOINTS, &self.key)?.as_deref() {
            Some([Value::Blob(blob)]) => Some(*blob),
            _ => None,
        })
    }

    /// Forgets the job's checkpoint once its result is kept.
    pub fn finish(&self) -> Result<(), Error> {
        self.core
            .put_records(CHECKPOINTS, &[(&self.key, None)], false)
    }
}

impl<P> JobContext<'_, P> {
    /// The snapshot the job reads; it never moves under the job.
    pub fn snapshot(&self) -> &PinnedSnapshot<P> {
        &self.job.snapshot
    }

    /// The previous run's last checkpoint, when this run resumes one.
    pub fn resumed(&self) -> Option<&[u8]> {
        self.resumed.as_deref()
    }

    /// Fails when the job was cancelled or ran out of budget.
    pub fn check_stop(&self) -> Result<(), Error> {
        Ok(self.work.checkpoint()?)
    }

    /// Charges `units` of work and `bytes` of memory to the job's budget.
    pub fn charge(&self, units: u64, bytes: u64) -> Result<(), Error> {
        Ok(self.work.charge(units, ChargedBytes::new(bytes))?)
    }

    /// Durably records `state` as the job's progress.
    pub fn checkpoint(&mut self, state: &[u8]) -> Result<BlobRef, Error> {
        self.work.checkpoint()?;
        let core = &self.job.core;
        core.admit()?;
        let id = core.rel.store().blobs().put(state)?;
        let blob = BlobRef::new(
            id.to_bytes(),
            id.to_bytes(),
            worth_id::usize_to_u64(state.len()),
        );
        let record = vec![Value::Blob(blob)];
        core.put_records(CHECKPOINTS, &[(&self.job.key, Some(record))], false)?;
        Ok(blob)
    }
}
