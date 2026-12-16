//! The jobs host of one open home: the service principal that keeps job
//! records, the key that signs leases, and where a job stands.
use std::sync::Arc;

use worth_query_decl::{Action, Declares, Record, WorthProgram};
use worth_query_host::{
    Ability, Draft, Grant, GrantTarget, Home, PrincipalId, RefusalKind, Rights, Run, Timestamp,
    MAIN,
};
use worth_sso::HybridSigningKey;

use crate::record::{Attempt, Issued};
use crate::{
    Error, Intakes, JobId, JobLeaseToken, JobRun, JobStatus, SettleJob, SignedJobLease, WorthJob,
};

/// The principal the host keeps job records as.
const SERVICE: &[u8] = b"worth.jobs.service";

/// A program that keeps jobs: it lists [`JobRun`] among its records and
/// [`SettleJob`] among its actions.
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not keep jobs",
    note = "list `worth_jobs::JobRun` among the program's records and `worth_jobs::SettleJob` among its actions"
)]
// v2-guard: law-trait
pub trait JobProgram:
    WorthProgram + Declares<Record, JobRun> + Declares<Action, SettleJob> + Send + Sync + 'static
{
}

impl<P> JobProgram for P where
    P: WorthProgram
        + Declares<Record, JobRun>
        + Declares<Action, SettleJob>
        + Send
        + Sync
        + 'static
{
}

/// The jobs of one open home. Clones share it.
pub struct JobHost<P>(pub(crate) Arc<Inner<P>>);

pub(crate) struct Inner<P> {
    pub home: Home<P>,
    pub service: PrincipalId,
    pub signer: HybridSigningKey,
    pub intakes: Intakes<P>,
}

impl<P> Clone for JobHost<P> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<P: JobProgram> JobHost<P> {
    /// The jobs of `home`, whose leases `signer` signs. Registers the
    /// service principal that keeps job records, with `Enter`, `Commit`,
    /// `Read` and `Write` on `MAIN` and nothing else, and the steward of
    /// staged jobs' intakes.
    pub fn open(home: Home<P>, signer: HybridSigningKey) -> Result<Self, Error> {
        let g = home.governance();
        let service = g.register_principal(SERVICE)?;
        let rights = [
            Ability::Enter,
            Ability::Commit,
            Ability::Read,
            Ability::Write,
        ];
        g.grant(&Grant::allow(
            g.grant_id(SERVICE),
            service,
            Rights::of(&rights),
            GrantTarget::Branch(MAIN),
        ))?;
        let intakes = Intakes::open(home.clone(), crate::intake_records::job::<P>)?;
        Ok(Self(Arc::new(Inner {
            home,
            service,
            signer,
            intakes,
        })))
    }

    pub fn home(&self) -> &Home<P> {
        &self.0.home
    }

    /// The intake branches staged jobs land on, to land or reject.
    pub fn intakes(&self) -> &Intakes<P> {
        &self.0.intakes
    }

    /// Refuses a staged kind whose policy is invalid or demands a quorum
    /// `MAIN`'s protection does not.
    pub(crate) fn require_admissible<J: WorthJob>(&self) -> Result<(), Error> {
        match J::ADMISSION.staging()? {
            Some(policy) => self.0.intakes.require_policy(policy),
            None => Ok(()),
        }
    }

    /// The token `lease` carries, once its signature verifies under this
    /// host's key and it names this home at its present recovery epoch.
    /// A lease from another home, a fork, a restored copy or before a
    /// reopen is refused alike.
    pub fn verify(&self, lease: &SignedJobLease) -> Result<JobLeaseToken, Error> {
        let home = &self.0.home;
        JobLeaseToken::verify(
            lease,
            self.0.signer.verifying_key(),
            home.home_id(),
            home.recovery_epoch(),
        )
    }

    /// Where job `job` stands; a job whose dispatch the effect ledger
    /// parked is dead-lettered whatever its record last said.
    pub fn status(&self, job: JobId) -> Result<JobStatus, Error> {
        let run = self.0.run(job)?;
        let status = run.status();
        let open = matches!(status, JobStatus::Pending | JobStatus::Running { .. });
        if open && run.effect() != 0 {
            let effect = self.0.home.effects().effect(run.effect())?;
            if effect.disposition().parked() {
                return Ok(JobStatus::DeadLettered {
                    effect_id: run.effect(),
                });
            }
        }
        Ok(status)
    }
}

impl<P: JobProgram> Inner<P> {
    /// Job `job`'s record as the service reads it.
    pub fn run(&self, job: JobId) -> Result<JobRun, Error> {
        let session = self.home.session(self.service)?;
        let found = session.record::<JobRun>(&job.key()?)?;
        Ok(found.ok_or(Error::UnknownJob)?.decode()?)
    }

    pub fn now(&self) -> Result<Timestamp, Error> {
        Ok(self.home.clock()?)
    }

    /// Changes job `job`'s record as the service, in one commit that reads
    /// it first: a concurrent admission or fence moves what it read, so
    /// the two serialize. `change` sees the home clock as this attempt of
    /// the commit reads it. Writes nothing when it changes nothing.
    pub fn settle<R>(
        &self,
        job: JobId,
        mut change: impl FnMut(&mut JobRun, Timestamp) -> Result<R, Error>,
    ) -> Result<R, Error> {
        self.settle_in(job, |_, run, now| change(run, now))
    }

    /// Issues attempt `generation` of effect `effect` to job `job`, in a
    /// commit that requires the job's agent active until it seals: no lease
    /// is handed to a deactivated agent, such as a suspended plugin, nor,
    /// for a lane that `serves` one agent, to another, and such a job ends
    /// refused instead, so the ledger sends it no more.
    pub fn issue(
        &self,
        job: JobId,
        (generation, effect): (u64, u64),
        serves: Option<PrincipalId>,
    ) -> Result<Issued, Error> {
        let issued = self.settle_in(job, |d, run, now| {
            if !run.is_ended() {
                let agent = run.authority()?.agent();
                if serves.is_some_and(|served| served != agent) {
                    run.refuse();
                    return Ok(Issued::Ended);
                }
                d.require_principal_active(agent)?;
            }
            run.issue(generation, effect, now)
        });
        match issued {
            Err(Error::Home(error)) if error.kind() == RefusalKind::Authz => {
                self.settle(job, |run, _| {
                    if !run.is_ended() {
                        run.refuse();
                    }
                    Ok(Issued::Ended)
                })
            }
            issued => issued,
        }
    }

    fn settle_in<R>(
        &self,
        job: JobId,
        mut change: impl FnMut(&mut Draft<'_, P, SettleJob>, &mut JobRun, Timestamp) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let session = self.home.session(self.service)?;
        let key = job.key()?;
        let acted =
            session.try_act::<SettleJob, _, Error>(Run::Fresh, self.service, None, |d| {
                let before = d.record::<JobRun>(&key)?.ok_or(Error::UnknownJob)?;
                let mut run = before.clone();
                let now = d.now()?;
                let answer = change(d, &mut run, now)?;
                if run != before {
                    d.put_record(run)?;
                }
                Ok(answer)
            })?;
        Ok(acted.executed()?.0)
    }

    /// Ends job `job` refused, if `attempt` still holds its live lease.
    pub fn refuse(&self, job: JobId, attempt: &Attempt) -> Result<(), Error> {
        self.settle(job, |run, _| {
            run.require_live(attempt)?;
            run.refuse();
            Ok(())
        })
    }
}
