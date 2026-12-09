//! Managed compute: a long job over one pinned snapshot, metered and
//! cancellable through `worth_exec::Work`, that checkpoints its progress
//! as a blob the home remembers under the job's key, so a restarted job
//! resumes from its last checkpoint instead of from scratch.

use std::sync::Arc;

use worth_exec::{CancellationSource, ChargedBytes, ExecutionBudget, Work, WorkLedger};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_store::BlobId;
use worth_value::{BlobRef, Value};

use crate::home::Core;
use crate::read::PinnedSnapshot;
use crate::schema::name_id;
use crate::session::Session;
use crate::Error;

/// A job over one snapshot.
pub struct ManagedComputeJob<P> {
    core: Arc<Core>,
    snapshot: PinnedSnapshot<P>,
    key: (EntityId, SchemaAspectId),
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

fn job_key(name: &str) -> (EntityId, SchemaAspectId) {
    let digest = blake3::Hasher::new_derive_key("worth.host.compute-job.v1")
        .update(name.as_bytes())
        .finalize();
    let slot = u64::from_le_bytes(digest.as_bytes()[..8].try_into().expect("eight bytes")) >> 1;
    let table = TableId::new(name_id("table", "worth.host.compute-job"));
    (
        EntityId::new(table, slot, 0),
        SchemaAspectId::new(name_id("aspect", "worth.host.compute-job")),
    )
}

impl<P> Session<P> {
    /// A job named `name` over the session's head now, within `budget`.
    pub fn compute_job(
        &self,
        name: &str,
        budget: ExecutionBudget,
    ) -> Result<ManagedComputeJob<P>, Error> {
        let snapshot = crate::read::ReadAccess::pin(self)?;
        Ok(ManagedComputeJob {
            core: self.core.clone(),
            snapshot,
            key: job_key(name),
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
        Ok(
            match self.core.rel.memo(self.key.0, self.key.1)?.as_deref() {
                Some([Value::Blob(blob)]) => Some(*blob),
                _ => None,
            },
        )
    }

    /// Forgets the job's checkpoint once its result is kept.
    pub fn finish(&self) -> Result<(), Error> {
        self.core.rel.memo_put(self.key.0, self.key.1, None)?;
        Ok(())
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
        let id = core.rel.store().blobs().put(state)?;
        let content: [u8; 32] =
            sha2::Digest::finalize(<sha2::Sha256 as sha2::Digest>::new_with_prefix(state)).into();
        let blob = BlobRef::new(content, id.to_bytes(), state.len() as u64);
        core.rel.memo_put(
            self.job.key.0,
            self.job.key.1,
            Some(vec![Value::Blob(blob)]),
        )?;
        Ok(blob)
    }
}
