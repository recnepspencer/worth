//! Dispatch and reconciliation of job effects. A claimed dispatch first
//! commits the attempt it issues, which requires the job's agent to be
//! active in that commit, and the agent a plugin's lane serves, and
//! otherwise ends the job refused, then signs
//! that attempt's lease and hands it to a worker; a status question about an attempt whose lease
//! has expired fences that attempt in a commit before it lets the ledger
//! send the job again. For a staged kind, each closes the intakes no
//! attempt it closed or ended can record any more.
use crate::record::RunState;
use std::sync::Arc;

use worth_query_decl::lowering::{Declares, Effect, QuestionOf};
use worth_query_decl::EntityId;
use worth_query_ops::{
    Dispatch, DriverOutcome, HomeWorkerBuilder, OpsHome, Probe, ReconcileOutcome,
};

use crate::host::Inner;
use crate::lease::LeaseTerms;
use crate::record::{Issued, Probed};
use crate::{Error, JobDispatch, JobHost, JobProgram, SignedJobLease, WorthJob};

/// One attempt of a job of kind `J`, as its worker receives it.
// v2-guard: plain-data
pub struct LeasedJob<J: WorthJob> {
    /// What the worker presents with its result.
    pub lease: SignedJobLease,
    /// The question's output, exactly as it was asked.
    pub question: QuestionOf<J::Answer>,
    /// One handle for each blob the question holds, in its encoding order.
    pub blobs: Vec<crate::JobInput>,
    pub(crate) delivery: ([u8; 32], u64, u64, u64),
}

impl<P: JobProgram> JobHost<P> {
    /// Serves jobs of kind `J` on `worker`: each claimed dispatch issues
    /// an attempt and hands its lease and question to `deliver`, which must
    /// not block on the work itself. Refused for a kind whose limits or
    /// staging policy are invalid. Each origin decides quorum at admission.
    ///
    /// Push the signed [assignment](LeasedJob) to the worker. Mount
    /// [the worker routes](crate::JobCompletions::mount) for input download,
    /// renewal, upload and completion. For a family, [pack](crate::Parts::pack)
    /// each upload and [encode](crate::Parts::encode) the result with its handles.
    /// Use `worth_query_host::InlineBytes` for the wire buffer and
    /// `worth_query_decl::InlineBytes<N>` for a bounded schema field.
    /// With `require_quorum`, protect the origin with a distinct approver or
    /// approval policy before dispatch. See the protected intake example
    /// `real_worker_downloads_renews_packs_and_lands` in Fund Workbench's
    /// `tests/suite/external.rs`.
    pub fn serve<'a, J: WorthJob>(
        &self,
        worker: HomeWorkerBuilder<'a, P>,
        deliver: impl Fn(LeasedJob<J>) -> Result<(), Error> + Send + Sync + 'static,
    ) -> Result<HomeWorkerBuilder<'a, P>, Error>
    where
        P: Declares<Effect, JobDispatch<J>>,
    {
        self.serve_for(worker, None, deliver)
    }

    /// Serves jobs of kind `J` as [`Self::serve`] does, and with `agent`,
    /// only that agent's: a job of another ends refused at dispatch.
    pub(crate) fn serve_for<'a, J: WorthJob>(
        &self,
        worker: HomeWorkerBuilder<'a, P>,
        agent: Option<EntityId>,
        deliver: impl Fn(LeasedJob<J>) -> Result<(), Error> + Send + Sync + 'static,
    ) -> Result<HomeWorkerBuilder<'a, P>, Error>
    where
        P: Declares<Effect, JobDispatch<J>>,
    {
        self.require_admissible::<J>()?;
        let sends = Arc::clone(&self.0);
        let probes = Arc::clone(&self.0);
        Ok(worker
            .on_effect::<JobDispatch<J>>(move |send, message| {
                // Uncertain until a probe reads the job's record.
                Ok(dispatch(&sends, send, message, (agent, &deliver))?)
            })
            .on_reconcile::<JobDispatch<J>>(move |probe, message| {
                Ok(reconcile(&probes, probe, message)?)
            }))
    }
}

fn dispatch<P: JobProgram, J: WorthJob>(
    inner: &Inner<P>,
    send: &Dispatch<'_>,
    message: &JobDispatch<J>,
    (serves, deliver): (
        Option<EntityId>,
        &impl Fn(LeasedJob<J>) -> Result<(), Error>,
    ),
) -> Result<DriverOutcome, Error> {
    let generation = send.attempt().generation();
    let effect = send.pin().effect();
    let job = message.job();
    let record = OpsHome::new(&inner.home).effect(effect)?;
    let inputs = record.intent().payload.inputs();
    if !inner
        .run(job)?
        .matches_dispatch::<J>(job, message.asked())?
    {
        return Ok(DriverOutcome::Failed);
    }
    let issued = inner.issue(
        job,
        (generation, effect),
        (send.origin(), J::PURPOSE),
        serves,
    )?;
    let ended = match issued {
        Issued::Lease(expires_at) => Ok(expires_at),
        Issued::Ended => Err(DriverOutcome::Completed),
    };
    let expires_at = match ended {
        Ok(expires_at) => expires_at,
        Err(outcome) => return inner.retire_staged::<J>(job, |_| true).map(|()| outcome),
    };
    let run = inner.run(job)?;
    let agent = run.authority()?.agent();
    let lease = LeaseTerms {
        home: inner.home.home_id(),
        epoch: OpsHome::new(&inner.home).recovery_epoch(),
        origin: send.origin(),
        effect,
        generation,
        job,
        agent,
        purpose: J::PURPOSE,
        kind: (J::DESTINATION, J::OPERATION),
        family: J::LIMITS.family,
        expires_at,
    }
    .sign(&inner.signer)?;
    deliver(LeasedJob {
        delivery: (job.to_bytes(), send.origin().get(), generation, run.lease),
        lease,
        question: message.question()?,
        blobs: (0..u64::try_from(inputs.len()).map_err(|_| Error::Corrupt)?)
            .map(|index| crate::JobInput {
                job: job.to_bytes(),
                index,
            })
            .collect(),
    })?;
    Ok(DriverOutcome::Accepted)
}

fn reconcile<P: JobProgram, J: WorthJob>(
    inner: &Inner<P>,
    probe: &Probe<'_>,
    message: &JobDispatch<J>,
) -> Result<ReconcileOutcome, Error> {
    let (generation, job) = (probe.through_generation(), message.job());
    if !inner
        .run(job)?
        .matches_dispatch::<J>(job, message.asked())?
    {
        return Ok(ReconcileOutcome::ProvenNotExecuted);
    }
    let probed = inner.settle(job, |run, now| run.probe(generation, now))?;
    // The intakes no attempt it closed can record any more are retired
    // before the ledger may send the job again.
    Ok(match probed {
        Probed::Ended => {
            inner.retire_staged::<J>(job, |_| true)?;
            ReconcileOutcome::Confirmed
        }
        Probed::Live(end) => {
            probe.live_until(end);
            ReconcileOutcome::StillUncertain
        }
        Probed::Closed => {
            inner.retire_staged::<J>(job, |attempt| attempt <= generation)?;
            ReconcileOutcome::ProvenNotExecuted
        }
    })
}
