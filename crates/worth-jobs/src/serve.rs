//! Dispatch and reconciliation of job effects. A claimed dispatch first
//! commits the attempt it issues, then signs that attempt's lease and
//! hands it to a worker; a status question about an attempt whose lease
//! has expired fences that attempt in a commit before it lets the ledger
//! send the job again.
use std::sync::Arc;

use worth_query_decl::{Declares, Effect};
use worth_query_host::{Dispatch, DriverOutcome, HomeWorkerBuilder, Probe, ReconcileOutcome};

use crate::host::Inner;
use crate::lease::LeaseTerms;
use crate::record::{Issued, Probed};
use crate::{Error, JobDispatch, JobHost, JobProgram, SignedJobLease, WorthJob};

/// One attempt of a job of kind `J`, as its worker receives it.
// v2-guard: plain-data
pub struct LeasedJob<J: WorthJob> {
    /// What the worker presents with its result.
    pub lease: SignedJobLease,
    pub input: J::Input,
}

impl<P: JobProgram> JobHost<P> {
    /// Serves jobs of kind `J` on `worker`: each claimed dispatch issues
    /// an attempt and hands its lease and input to `deliver`, which must
    /// not block on the work itself. Refused for a staged kind whose
    /// policy is invalid or demands a quorum `MAIN`'s protection does not.
    pub fn serve<'a, J: WorthJob>(
        &self,
        worker: HomeWorkerBuilder<'a, P>,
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
                dispatch(&sends, send, message, &deliver)
                    .unwrap_or_else(|error| failed(&error, DriverOutcome::Uncertain))
            })
            .on_reconcile::<JobDispatch<J>>(move |probe, message| {
                reconcile(&probes, probe, message)
                    .unwrap_or_else(|error| failed(&error, ReconcileOutcome::StillUncertain))
            }))
    }
}

fn dispatch<P: JobProgram, J: WorthJob>(
    inner: &Inner<P>,
    send: &Dispatch<'_>,
    message: &JobDispatch<J>,
    deliver: &impl Fn(LeasedJob<J>) -> Result<(), Error>,
) -> Result<DriverOutcome, Error> {
    let generation = send.attempt().generation();
    let effect = send.pin().effect();
    let job = message.job();
    let issued = inner.settle(job, |run, now| run.issue(generation, effect, now))?;
    let expires_at = match issued {
        Issued::Lease(expires_at) => expires_at,
        Issued::Exhausted => return Ok(DriverOutcome::Failed),
        Issued::Ended => return Ok(DriverOutcome::Completed),
    };
    let agent = inner.run(job)?.authority()?.agent();
    let lease = LeaseTerms {
        home: inner.home.home_id(),
        epoch: inner.home.recovery_epoch(),
        effect,
        generation,
        job,
        agent,
        purpose: J::PURPOSE,
        kind: (J::DESTINATION, J::OPERATION),
        expires_at,
    }
    .sign(&inner.signer)?;
    deliver(LeasedJob {
        lease,
        input: message.input().clone(),
    })?;
    Ok(DriverOutcome::Accepted)
}

fn reconcile<P: JobProgram, J: WorthJob>(
    inner: &Inner<P>,
    probe: &Probe<'_>,
    message: &JobDispatch<J>,
) -> Result<ReconcileOutcome, Error> {
    let generation = probe.through_generation();
    let probed = inner.settle(message.job(), |run, now| Ok(run.probe(generation, now)))?;
    Ok(match probed {
        Probed::Ended => ReconcileOutcome::Confirmed,
        Probed::Live => ReconcileOutcome::StillUncertain,
        Probed::Closed => ReconcileOutcome::ProvenNotExecuted,
    })
}

/// Reports a handler that could not answer, as the home's worker reports
/// its own, and answers `fallback`, which never lets a job be sent again.
pub(crate) fn failed<T>(error: &Error, fallback: T) -> T {
    use std::io::Write;
    let _written = writeln!(std::io::stderr(), "Job handler failed: {error}");
    fallback
}
