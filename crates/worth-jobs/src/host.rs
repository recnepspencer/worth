//! Home-owned job records, lease signing and worker settlement.
use crate::record::uploads::RunUploads;
use crate::record::{Attempt, Issued};
use crate::record::{RunControl, RunState};
use crate::{Error, Intakes, JobId, JobLeaseToken, JobRun, JobStatus, SignedJobLease, WorthJob};
use std::sync::Arc;
use worth_query_decl::lowering::{Declares, ProgramScope, Record};
use worth_query_decl::{
    lowering::RefusalOf, EntityId, EntityRef, PurposeId, Timestamp, WorthProgram,
};
use worth_query_host::{BranchId, GovernanceTx, Home, Session};
use worth_query_ops::{
    EffectStanding, JobDecision, OpsGovernanceTxExt, OpsHome, PlatformRecordGrant, RecordWatch,
};
use worth_sso::HybridSigningKey;

/// A program that keeps jobs.
#[diagnostic::on_unimplemented(message = "list worth_jobs::JobRun among the program's records")]
// v2-guard: law-trait
pub trait JobProgram: WorthProgram + Declares<Record, JobRun> + Send + Sync + 'static {}
impl<P> JobProgram for P where P: WorthProgram + Declares<Record, JobRun> + Send + Sync + 'static {}

/// The jobs of one open home. Clones share it.
pub struct JobHost<P: ProgramScope>(pub(crate) Arc<Inner<P>>);

pub(crate) struct Inner<P: ProgramScope> {
    pub home: Home<P>,
    pub grant: Arc<PlatformRecordGrant<P>>,
    pub signer: HybridSigningKey,
    pub intakes: Intakes<P>,
}

impl<P: ProgramScope> Clone for JobHost<P> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<P: JobProgram> JobHost<P> {
    /// The jobs of `home`, whose leases `signer` signs.
    pub fn open(home: Home<P>, signer: HybridSigningKey) -> Result<Self, Error> {
        let intakes = Intakes::open(
            home.clone(),
            crate::intake_records::job::<P>,
            crate::intake_records::attach_job_land::<P>,
            crate::intake_records::reject_job::<P>,
        )?;
        let grant = Arc::new(OpsHome::new(&home).platform_record_grant::<JobRun>()?);
        Ok(Self(Arc::new(Inner {
            grant,
            home,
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

    /// The limits of a kind this host may serve. Target protection is
    /// checked once the dispatch names its origin.
    pub(crate) fn require_admissible<J: WorthJob>(&self) -> Result<crate::JobLimits, Error> {
        J::ADMISSION.staging()?;
        crate::JobLimits::of::<P, J>()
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
            OpsHome::new(home).recovery_epoch(),
        )
    }

    /// Only the requester, still able to enter and read the origin in this
    /// open Home, may inspect the job. Absent and hidden jobs agree.
    pub fn status(&self, viewer: &Session<P>, job: JobId) -> Result<JobStatus, Error> {
        self.0.home.govern_read(|g| {
            let key = job.key()?;
            let mut run = visible(g, viewer, &key)?;
            let status = run.status()?;
            if run.is_ended() {
                return Ok(status);
            }
            let id = delivery_id(g, &key, &run)?;
            match g.origin_effect(id, run.origin())? {
                EffectStanding::Parked => Ok(JobStatus::DeadLettered { effect_id: id }),
                EffectStanding::Live | EffectStanding::Settled => Ok(status),
                EffectStanding::Withdrawn => {
                    run.refuse();
                    run.status()
                }
            }
        })
    }

    /// The job asked through answer row `row`, for a caller that kept the
    /// row and lost the reply: it stands on `viewer`'s current branch. Only
    /// the requester is told, as for [`Self::status`]; a row nobody
    /// dispatched and a job another asked for are the same
    /// [`Error::UnknownJob`].
    pub fn issued<J: WorthJob>(
        &self,
        viewer: &Session<P>,
        row: EntityRef<J::Answer>,
    ) -> Result<JobId, Error> {
        let job = JobId::for_row::<J>(viewer.current_branch()?, row.id());
        let key = job.key()?;
        self.0
            .home
            .govern_read(|g| visible(g, viewer, &key).map(drop))?;
        Ok(job)
    }

    /// Why the answer's check refused the value of job `job`, once
    /// [`Self::status`] tells [`AnswerRefused`](JobStatus::AnswerRefused);
    /// `None` before. Told to the requester alone.
    pub fn refusal<J: WorthJob>(
        &self,
        viewer: &Session<P>,
        job: JobId,
    ) -> Result<Option<RefusalOf<J::Answer>>, Error> {
        let key = job.key()?;
        let run = self.0.home.govern_read(|g| visible(g, viewer, &key))?;
        if run.kind() != (J::DESTINATION, J::OPERATION) {
            return Err(Error::UnknownJob);
        }
        let reason = run
            .refusal()
            .map(|reason| worth_value::decode_admitted(reason, worth_value::DecodeBudget::STORED));
        Ok(reason.transpose()?)
    }

    /// The requester must still be able to enter and read the origin.
    /// Wakes `watcher` when job `job`'s record changes: an attempt leased,
    /// progress told, a result landed or the job refused. Read
    /// [`Self::status`] on each wake. This also watches the ledger, which can park a dispatch
    /// without writing the job's record.
    pub fn watch(
        &self,
        job: JobId,
        watcher: &Session<P>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<RecordWatch, Error> {
        let home = &self.0.home;
        let key = job.key()?;
        let effect = home.govern_read(|g| {
            let run = visible(g, watcher, &key)?;
            (!run.is_ended())
                .then(|| delivery_id(g, &key, &run))
                .transpose()
        })?;
        OpsHome::new(home)
            .watch_record::<JobRun>(watcher, &key, effect, wake)
            .map_err(|error| {
                if error.code() == "HOST_UNSUPPORTED" {
                    Error::UnknownJob
                } else {
                    Error::Home(error)
                }
            })
    }
}

fn delivery_id<P: JobProgram>(
    g: &mut GovernanceTx<'_, P, false>,
    key: &worth_query_decl::InlineBytes<32>,
    run: &JobRun,
) -> Result<u64, Error> {
    if run.effect() == 0 {
        Ok(g.record_effect_id::<JobRun>(key, run.ordinal())?)
    } else {
        Ok(run.effect())
    }
}

fn visible<P: JobProgram>(
    g: &mut GovernanceTx<'_, P, false>,
    viewer: &Session<P>,
    key: &worth_query_decl::InlineBytes<32>,
) -> Result<JobRun, Error> {
    let run = g.record::<JobRun>(key)?;
    let requester = match &run {
        Some(run) => run.requester()? == viewer.principal(),
        None => false,
    };
    let access = match &run {
        Some(run) if requester => g.viewer_can_read(viewer, run.origin())?,
        Some(_) | None => false,
    };
    if worth_query_ops::job_disclosure(run.is_some(), requester, access) != JobDecision::Open {
        return Err(Error::UnknownJob);
    }
    run.ok_or(Error::UnknownJob)
}

impl<P: JobProgram> Inner<P> {
    /// Job `job`'s home record as governance reads it.
    pub fn run(&self, job: JobId) -> Result<JobRun, Error> {
        self.home.govern_read(|g| {
            let run = g.record::<JobRun>(&job.key()?)?.ok_or(Error::UnknownJob)?;
            run.validate_state()?;
            Ok(run)
        })
    }

    /// A verified token can be passed between Rust hosts. Check the
    /// verifying key too, even if the homes share an id and epoch.
    pub(crate) fn attempt(&self, token: &JobLeaseToken) -> Result<Attempt, Error> {
        if !token.issued_by(self.signer.verifying_key())
            || token.home() != self.home.home_id()
            || token.recovery_epoch() != OpsHome::new(&self.home).recovery_epoch()
        {
            return Err(Error::LeaseRefused);
        }
        if token.expires_at().is_expired_at(self.home.clock()?) {
            return Err(Error::LeaseExpired);
        }
        Ok(Attempt {
            generation: token.attempt(),
            expires_at: token.expires_at(),
        })
    }

    /// Changes job `job`'s record through governance, in one commit that reads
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
    pub(crate) fn issue(
        &self,
        job: JobId,
        (generation, effect): (u64, u64),
        (origin, purpose): (BranchId, PurposeId),
        serves: Option<EntityId>,
    ) -> Result<Issued, Error> {
        let issued = self.settle_in(job, |d, run, now| {
            if !run.is_ended() {
                let agent = run.authority()?.agent();
                if run.origin() != origin || serves.is_some_and(|served| served != agent) {
                    run.refuse();
                    return Ok(Issued::Ended);
                }

                if d.require_current_effect(effect, run.origin(), agent, purpose)? != generation {
                    return Err(Error::StaleAttempt);
                }
            }
            let issued = run.issue(generation, effect, now)?;
            if let Issued::Lease(_) = issued {
                let (question, row) = run.asked(effect, false)?;
                d.require_effect_question(question, row)?;
            }
            Ok(issued)
        });
        match issued {
            Err(error) if error.withdrawn() => self.settle(job, |run, _| {
                if !run.is_ended() {
                    run.refuse();
                }
                Ok(Issued::Ended)
            }),
            issued => issued,
        }
    }

    pub(crate) fn settle_in<R>(
        &self,
        job: JobId,
        mut change: impl FnMut(&mut GovernanceTx<'_, P>, &mut JobRun, Timestamp) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let key = job.key()?;
        self.home
            .govern(|d| {
                let before = d.record::<JobRun>(&key)?.ok_or(Error::UnknownJob)?;
                before.validate_state()?;
                let mut run = before.clone();
                let now = d.now()?;
                let answer = change(d, &mut run, now)?;
                if run.is_ended() && !before.is_ended() {
                    let id = if before.effect() == 0 {
                        d.record_effect_id::<JobRun>(&key, before.ordinal())?
                    } else {
                        before.effect()
                    };
                    d.release_effect_inputs(id)?;
                }
                if run.releases_uploads(&before) {
                    run.release_uploads(d)?;
                }
                if run != before {
                    d.put_record(run)?;
                }
                Ok(answer)
            })
            .map(|(answer, _)| answer)
    }

    /// Ends job `job` refused, if `attempt` still holds its live lease:
    /// for the typed `reason` its value was wrong, or without one because
    /// its question or its authority no longer stands.
    pub fn refuse(
        &self,
        job: JobId,
        attempt: &Attempt,
        reason: Option<&[u8]>,
    ) -> Result<(), Error> {
        self.settle_in(job, |g, run, _| {
            run.require_live(attempt)?;
            // An independent ledger settlement owns its disposition. Never
            // turn a confirmed or parked dispatch into an authority refusal.
            if matches!(
                g.origin_effect(run.effect(), run.origin())?,
                EffectStanding::Live
            ) {
                match reason {
                    Some(reason) => run.refuse_value(reason)?,
                    None => run.refuse(),
                }
            }
            Ok(())
        })
    }
}
