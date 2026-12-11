//! Managed compute: a long job over one pinned snapshot, metered and
//! cancellable through `worth_exec::Work`, that checkpoints its progress
//! as a blob the home records under the job's key, so a restarted job
//! resumes from its last checkpoint instead of from scratch. The key binds
//! the principal, the branch and what the principal's view discloses, so
//! a checkpoint is never resumed by a reader who could not have computed
//! it.

use std::sync::Arc;

use worth_exec::{CancellationSource, ChargedBytes, ExecutionBudget, Work, WorkLedger};
use worth_id::{Derivation, Domain};
use worth_store::BlobId;
use worth_value::{BlobRef, Value};

use crate::home::{corrupt, Core, HostRecord};
use crate::lifecycle::FrontDoorOp;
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
/// A job's last checkpoint.
struct Checkpoint {
    job: [u8; 32],
    state: BlobRef,
}

impl HostRecord for Checkpoint {
    const SPACE: &'static str = "worth.host.compute-checkpoint";
    const INDEXED: bool = false;

    fn key(&self) -> Vec<u8> {
        self.job.to_vec()
    }

    fn fields(&self) -> Vec<Value> {
        vec![Value::blob(self.state)]
    }

    fn decode(key: &[u8], fields: &[Value]) -> Result<Self, Error> {
        match (key.try_into(), fields) {
            (Ok(job), [Value::Blob(state)]) => Ok(Self {
                job,
                state: **state,
            }),
            _ => Err(corrupt("compute checkpoint record")),
        }
    }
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
    /// A job named `name` over the session's head now, within `budget`.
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
        self.core.admit(FrontDoorOp::Compute)?;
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
        self.core.admit(FrontDoorOp::Compute)?;
        let found = self.core.records().get::<Checkpoint>(&self.key)?;
        Ok(found.map(|checkpoint| checkpoint.state))
    }

    /// Forgets the job's checkpoint once its result is kept.
    pub fn finish(&self) -> Result<(), Error> {
        self.core.admit(FrontDoorOp::Compute)?;
        (self.core.records()).edit(|records| records.remove::<Checkpoint>(&self.key))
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
        let checkpoint = Checkpoint {
            job: self.job.key,
            state: blob,
        };
        core.records().edit(|records| records.put(&checkpoint))?;
        Ok(blob)
    }
}
