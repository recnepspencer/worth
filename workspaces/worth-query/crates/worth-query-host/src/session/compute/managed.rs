//! Managed computations that yield between bounded advances.
//!
//! A handle owns its job and nothing else. Each advance admits a fresh request
//! under the Session that minted its budget, runs steps on the job's own data
//! and releases that request, so a parked handle holds no lease, lock or
//! snapshot.

use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::application_contribution::{
    WorthQueryAdvancementDenial, WorthQueryManagedComputationCheckpoint,
    WorthQueryManagedComputationDenial,
};

use super::SessionCompute;
use crate::session::WorthQueryHostSession;

/// A computation that does its work in steps, on data it owns.
pub trait ManagedComputeJob: 'static {
    type Output;
    type Stopped;

    /// Do one bounded unit of work. A long step polls `checkpoint` so
    /// cancellation and deadlines reach it, and charges it where the Session's
    /// policy carries accounting.
    fn step(
        &mut self,
        checkpoint: &mut WorthQueryManagedComputationCheckpoint<'_>,
    ) -> Result<ManagedComputeStep<Self::Output>, WorthQueryManagedComputationDenial<Self::Stopped>>;
}

/// What one step reports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ManagedComputeStep<Output> {
    /// More remains. `work` is spent from the advance's budget, at least one
    /// unit; `percent` is the job's own progress estimate.
    Progress {
        percent: u8,
        work: u64,
    },
    Complete(Output),
}

/// What one advance reached.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ComputeProgress<Output> {
    /// The budget is spent; the percent is the job's last estimate.
    Yielded(u8),
    Completed(Output),
}

/// Work a Session funds for managed computations, typically one frame's share.
pub struct ComputeBudget<'call, 'home, Schema: ApplicationSchema, Program> {
    session: &'call WorthQueryHostSession<'home, Schema, Program>,
    remaining: u64,
}

impl<Schema: ApplicationSchema, Program> ComputeBudget<'_, '_, Schema, Program> {
    /// Units the next advance may still spend.
    pub const fn remaining(&self) -> u64 {
        self.remaining
    }
}

/// A started managed computation. Dropping it disposes the job.
pub struct ManagedComputeHandle<Job: ManagedComputeJob> {
    job: Option<Job>,
    percent: u8,
}

#[derive(Debug)]
pub enum ManagedComputeDenial<Stopped> {
    /// The job completed, or an earlier step refused.
    Ended,
    /// The Session could not fund this advance. No step ran.
    Admission(WorthQueryAdvancementDenial),
    /// The request stopped or a step refused. The trailing request poll runs
    /// only after the steps return successfully. If the request stops, use
    /// [`ManagedComputeHandle::is_ended`] to see if the job is still available.
    Computation(WorthQueryManagedComputationDenial<Stopped>),
}

worth_query_admission::query_denial_report!(
    impl [Stopped: std::fmt::Debug + Send + Sync + 'static] ManagedComputeDenial<Stopped>,
    "query.host.compute.managed", "The managed computation could not advance.",
    match {
        Self::Ended => (Conflict),
        Self::Admission(cause) => (from cause),
        Self::Computation(cause) => (from cause),
    }
);

impl<'call, 'home, Schema: ApplicationSchema, Program>
    SessionCompute<'call, 'home, Schema, Program>
{
    /// Hold `job` for later advances. No step runs yet.
    pub fn start_managed<Job: ManagedComputeJob>(&self, job: Job) -> ManagedComputeHandle<Job> {
        ManagedComputeHandle {
            job: Some(job),
            percent: 0,
        }
    }

    /// Fund up to `units` of managed work under this Session's policy,
    /// cancellation and deadline.
    pub fn budget(&self, units: u64) -> ComputeBudget<'call, 'home, Schema, Program> {
        ComputeBudget {
            session: self.session,
            remaining: units,
        }
    }
}

impl<Job: ManagedComputeJob> ManagedComputeHandle<Job> {
    /// Run steps until the job completes or `budget` is spent. A spent budget
    /// runs none.
    ///
    /// A step that completes, refuses or panics disposes the job.
    pub fn advance<Schema: ApplicationSchema, Program>(
        &mut self,
        budget: &mut ComputeBudget<'_, '_, Schema, Program>,
    ) -> Result<ComputeProgress<Job::Output>, ManagedComputeDenial<Job::Stopped>> {
        if self.is_ended() {
            return Err(ManagedComputeDenial::Ended);
        }
        if budget.remaining == 0 {
            return Ok(ComputeProgress::Yielded(self.percent));
        }
        let session = budget.session;
        session
            .with_funded_advancement(&session.fresh_scope(), |phase| {
                worth_query_execution::facade::application_home_integration::run_unplaced_computation(
                    &phase,
                    session.home.graph_runtime().product_runtime(),
                    |checkpoint| self.run_steps(&mut budget.remaining, checkpoint),
                )
            })
            .map_err(ManagedComputeDenial::Admission)?
            .map_err(ManagedComputeDenial::Computation)
    }

    /// Whether no job is left to advance.
    pub const fn is_ended(&self) -> bool {
        self.job.is_none()
    }

    /// Dispose the job and everything it owns.
    pub fn cancel(self) {}

    fn run_steps(
        &mut self,
        remaining: &mut u64,
        checkpoint: &mut WorthQueryManagedComputationCheckpoint<'_>,
    ) -> Result<ComputeProgress<Job::Output>, WorthQueryManagedComputationDenial<Job::Stopped>>
    {
        while *remaining > 0 {
            checkpoint.poll()?;
            // Out of the handle while it steps, so a refusal or panic drops it.
            let Some(mut job) = self.job.take() else {
                break;
            };
            match job.step(checkpoint)? {
                ManagedComputeStep::Complete(output) => {
                    return Ok(ComputeProgress::Completed(output));
                }
                ManagedComputeStep::Progress { percent, work } => {
                    self.percent = percent.min(100);
                    *remaining = remaining.saturating_sub(work.max(1));
                    self.job = Some(job);
                }
            }
        }
        Ok(ComputeProgress::Yielded(self.percent))
    }
}
