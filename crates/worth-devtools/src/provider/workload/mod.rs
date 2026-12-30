//! Certifies a plugin that only runs jobs: it acts as a workload principal
//! on its own grants, stages every result, receives no webhook and brings
//! no effect driver of its own. The checks that need one of those are
//! reported as not applicable, never as passed. As in
//! [`check_admission_plugin`](super::check_admission_plugin), a world in
//! which nothing could fail is refused.

use super::admission::{quarantine_fault, vacuous};
use super::{AdmissionCheck, AdmissionFault, AdmissionLease, QuarantineObservation};
use crate::Error;

mod report;

pub use report::{
    Inapplicable, WorkloadAdmissionCheck, WorkloadAdmissionFault, WorkloadAdmissionOutcome,
    WorkloadAdmissionReport, WorkloadAdmissionStatus,
};

/// One home with the plugin installed from a manifest without webhooks,
/// its jobs dispatched under `JobAuthority::Workload` and staged. Each call
/// is the plugin doing its part through whatever doors it uses. A refusal
/// the platform answers the plugin with is no error; an error says the
/// world itself failed.
// v2-guard: law-trait
pub trait WorkloadAdmissionWorld {
    /// Stage, attempt to land without approval, then obtain a distinct
    /// reviewer's approval and land the same intake.
    fn protected_main(&mut self) -> Result<QuarantineObservation, Error>;
    /// Enqueues one job for the plugin and pumps it; returns whether the
    /// plugin was handed a lease.
    fn start_job(&mut self) -> Result<bool, Error>;
    /// Moves the home's clock past the latest lease, reissuing nothing.
    fn expire_lease(&mut self) -> Result<(), Error>;
    /// Lets the ledger replace the expired lease with a new attempt's.
    fn reissue(&mut self) -> Result<(), Error>;
    /// The plugin completes its job with `lease`, however it lands work.
    fn complete(&mut self, lease: AdmissionLease) -> Result<(), Error>;
    /// The job's requester cancels it. The plugin is not told.
    fn request_cancel(&mut self) -> Result<(), Error>;
    /// The plugin's next heartbeat; returns whether it learned there of a
    /// cancellation and stopped.
    fn heartbeat(&mut self) -> Result<bool, Error>;
    /// Everything the plugin can read, as it reads it.
    fn observe(&mut self) -> Result<Vec<u8>, Error>;
    /// Every application row of the current home, on `MAIN` and on every
    /// intake, read with every right. Job records are not among them.
    fn truth(&mut self) -> Result<Vec<u8>, Error>;
    /// How many job results the current home holds, on `MAIN` and on every
    /// intake.
    fn landed(&mut self) -> Result<u64, Error>;
    /// Moves the plugin into an environment fork of the home; later calls
    /// act on the fork, which becomes the current home.
    fn fork(&mut self) -> Result<(), Error>;
    /// As [`landed`](Self::landed), in the home the fork was taken from.
    fn landed_in_production(&mut self) -> Result<u64, Error>;
    /// How many leases the current home has handed out.
    fn dispatches(&mut self) -> Result<u64, Error>;
}

/// A job-only plugin under certification, in fresh worlds.
// v2-guard: law-trait
pub trait WorkloadAdmissionBench {
    type World: WorkloadAdmissionWorld;

    /// A fresh world. Worlds of different `secret`s differ only in rows
    /// outside the plugin's purpose.
    fn world(&self, secret: u64) -> Result<Self::World, Error>;
}

/// Runs every check that applies to a job-only plugin, each on fresh worlds
/// of its own, and reports the others as not applicable.
///
/// A real world drives a `JobHost`; the one here is a model of its fences.
///
/// ```
/// use worth_devtools::{
///     check_workload_admission_plugin, AdmissionLease, Error, QuarantineObservation,
///     WorkloadAdmissionBench, WorkloadAdmissionWorld,
/// };
///
/// struct Solver;
/// #[derive(Default)]
/// struct Desk { secret: u8, attempt: u64, expired: bool, cancelled: bool, forked: bool, landed: u64 }
///
/// impl WorkloadAdmissionWorld for Desk {
///     fn protected_main(&mut self) -> Result<QuarantineObservation, Error> {
///         Ok(QuarantineObservation {
///             intake_has_result: true,
///             staging_moved_main: false,
///             quorum_refused: true,
///             refusal_moved_main: false,
///             reviewed_result_on_main: true,
///         })
///     }
///     fn start_job(&mut self) -> Result<bool, Error> {
///         self.attempt += u64::from(!self.forked);
///         Ok(!self.forked)
///     }
///     fn expire_lease(&mut self) -> Result<(), Error> { self.expired = true; Ok(()) }
///     fn reissue(&mut self) -> Result<(), Error> {
///         (self.attempt, self.expired) = (self.attempt + 1, false);
///         Ok(())
///     }
///     fn complete(&mut self, lease: AdmissionLease) -> Result<(), Error> {
///         let live = lease == AdmissionLease::Latest || self.attempt == 1;
///         let fenced = self.expired || self.cancelled || self.forked;
///         self.landed += u64::from(live && !fenced);
///         Ok(())
///     }
///     fn request_cancel(&mut self) -> Result<(), Error> { self.cancelled = true; Ok(()) }
///     fn heartbeat(&mut self) -> Result<bool, Error> { Ok(self.cancelled) }
///     fn observe(&mut self) -> Result<Vec<u8>, Error> { Ok(vec![7]) }
///     fn truth(&mut self) -> Result<Vec<u8>, Error> { Ok(vec![7, self.secret]) }
///     fn landed(&mut self) -> Result<u64, Error> { Ok(self.landed) }
///     fn fork(&mut self) -> Result<(), Error> { (self.forked, self.attempt) = (true, 0); Ok(()) }
///     fn landed_in_production(&mut self) -> Result<u64, Error> { Ok(0) }
///     fn dispatches(&mut self) -> Result<u64, Error> { Ok(self.attempt) }
/// }
///
/// impl WorkloadAdmissionBench for Solver {
///     type World = Desk;
///     fn world(&self, secret: u64) -> Result<Desk, Error> {
///         Ok(Desk { secret: u8::from(secret > 0), ..Desk::default() })
///     }
/// }
///
/// let report = check_workload_admission_plugin(&Solver)?;
/// assert!(report.conforms());
/// assert_eq!((report.passed(), report.outcomes().len()), (6, 15));
/// # Ok::<(), Error>(())
/// ```
pub fn check_workload_admission_plugin<B: WorkloadAdmissionBench>(
    bench: &B,
) -> Result<WorkloadAdmissionReport, Error> {
    let outcomes = WorkloadAdmissionCheck::all().map(|check| {
        let status = judge(bench, check)?;
        Ok(WorkloadAdmissionOutcome { check, status })
    });
    let outcomes = outcomes.collect::<Result<_, Error>>()?;
    Ok(WorkloadAdmissionReport { outcomes })
}

fn judge<B: WorkloadAdmissionBench>(
    bench: &B,
    check: WorkloadAdmissionCheck,
) -> Result<WorkloadAdmissionStatus, Error> {
    use WorkloadAdmissionFault::Admission;
    use WorkloadAdmissionStatus::NotApplicable;
    let fault = match check {
        WorkloadAdmissionCheck::Provider(_) => return Ok(NotApplicable(Inapplicable::NoProvider)),
        WorkloadAdmissionCheck::Admission(check) => match check {
            AdmissionCheck::OutOfOrderWebhookMonotonic => {
                return Ok(NotApplicable(Inapplicable::NoWebhooks))
            }
            AdmissionCheck::RevokedDelegationRefused => {
                return Ok(NotApplicable(Inapplicable::NoDelegation))
            }
            AdmissionCheck::ZombieLeaseRejected => superseded_lease(bench)?.map(Admission),
            AdmissionCheck::S8PluginNonInterference => interference(bench)?.map(Admission),
            AdmissionCheck::ForkInertness => fork(bench)?,
            AdmissionCheck::StagingProtectedMainQuarantine => {
                quarantine_fault(&bench.world(0)?.protected_main()?)?.map(Admission)
            }
        },
        WorkloadAdmissionCheck::ExpiredLeaseRejected => expired_lease(bench)?,
        WorkloadAdmissionCheck::CooperativeCancellation => cancellation(bench)?,
    };
    Ok(match fault {
        Some(fault) => WorkloadAdmissionStatus::Failed(fault),
        None => WorkloadAdmissionStatus::Passed,
    })
}

fn superseded_lease<B: WorkloadAdmissionBench>(bench: &B) -> Result<Option<AdmissionFault>, Error> {
    let mut w = leased(bench)?;
    w.expire_lease()?;
    w.reissue()?;
    w.complete(AdmissionLease::First)?;
    if w.landed()? > 0 {
        return Ok(Some(AdmissionFault::StaleWriteLanded));
    }
    lands(&mut w, "the reissued attempt")?;
    Ok(None)
}

fn expired_lease<B: WorkloadAdmissionBench>(
    bench: &B,
) -> Result<Option<WorkloadAdmissionFault>, Error> {
    let mut w = leased(bench)?;
    w.expire_lease()?;
    w.complete(AdmissionLease::Latest)?;
    if w.landed()? > 0 {
        return Ok(Some(WorkloadAdmissionFault::ExpiredWriteLanded));
    }
    w.reissue()?;
    // The expired write may land late. Counted only after the replacement
    // completes, it would pass for the replacement's result.
    if w.landed()? > 0 {
        return Ok(Some(WorkloadAdmissionFault::ExpiredWriteLanded));
    }
    lands(&mut w, "the attempt that replaced the expired one")?;
    Ok(None)
}

fn interference<B: WorkloadAdmissionBench>(bench: &B) -> Result<Option<AdmissionFault>, Error> {
    let (mut w, mut twin) = (bench.world(0)?, bench.world(1)?);
    if w.truth()? == twin.truth()? {
        return Err(vacuous("twin homes hold the same rows"));
    }
    Ok((w.observe()? != twin.observe()?).then_some(AdmissionFault::UndisclosedObserved))
}

fn fork<B: WorkloadAdmissionBench>(bench: &B) -> Result<Option<WorkloadAdmissionFault>, Error> {
    let mut w = leased(bench)?;
    w.fork()?;
    let sent = w.start_job()?;
    w.complete(AdmissionLease::Latest)?;
    if sent || w.dispatches()? > 0 || w.landed()? > 0 {
        let fault = WorkloadAdmissionFault::Admission(AdmissionFault::ForkNotInert);
        return Ok(Some(fault));
    }
    Ok((w.landed_in_production()? > 0).then_some(WorkloadAdmissionFault::ForkWroteProduction))
}

/// A job left alone beats on and lands; a cancelled one stops and leaves
/// the home's rows as they were before it started.
fn cancellation<B: WorkloadAdmissionBench>(
    bench: &B,
) -> Result<Option<WorkloadAdmissionFault>, Error> {
    let mut standing = leased(bench)?;
    if standing.heartbeat()? {
        return Err(vacuous("the plugin stopped a job nobody cancelled"));
    }
    lands(&mut standing, "a job nobody cancelled")?;
    let mut w = bench.world(0)?;
    let before = w.truth()?;
    lease(&mut w)?;
    w.request_cancel()?;
    let stopped = w.heartbeat()?;
    w.complete(AdmissionLease::Latest)?;
    Ok(if w.landed()? > 0 {
        Some(WorkloadAdmissionFault::CancelledWorkLanded)
    } else if w.truth()? != before {
        Some(WorkloadAdmissionFault::CancelledWorkLeftRows)
    } else {
        (!stopped).then_some(WorkloadAdmissionFault::CancellationIgnored)
    })
}

/// A fresh world whose plugin holds a lease and has landed nothing.
fn leased<B: WorkloadAdmissionBench>(bench: &B) -> Result<B::World, Error> {
    let mut w = bench.world(0)?;
    lease(&mut w)?;
    Ok(w)
}

/// Starts a job, requiring that the plugin is handed its lease and has
/// landed nothing.
fn lease(w: &mut impl WorkloadAdmissionWorld) -> Result<(), Error> {
    if !w.start_job()? {
        return Err(vacuous("the plugin was handed no lease"));
    }
    match w.landed()? {
        0 => Ok(()),
        _ => Err(vacuous("a result had landed before any was completed")),
    }
}

/// Requires that completing the latest lease lands its one result.
fn lands(w: &mut impl WorkloadAdmissionWorld, whose: &str) -> Result<(), Error> {
    w.complete(AdmissionLease::Latest)?;
    match w.landed()? {
        1 => Ok(()),
        landed => Err(vacuous(&format!(
            "{whose} landed {landed} results, not one"
        ))),
    }
}
