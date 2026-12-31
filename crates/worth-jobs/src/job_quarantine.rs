//! Quarantined admission of a staged job, in two commits, since an intake may
//! change no home record. The first runs on the intake branch the job's
//! attempt and result name, as the job's agent for its purpose, only at
//! the intake's fork head: it requires every fence of a direct admission,
//! the original dispatch live included, and the agent's grant on the
//! intake, and writes the answer there. The second, through
//! home governance, requires them all again with the agent active and its
//! intake grant standing, and ends the job quarantined on that intake. A
//! retry after a crash between them finds the intake ahead of its fork and
//! goes straight to the second; a racing retry that loses the first drafts
//! again, finds that commit or the job's record and answers the same, so
//! the result is written once. Nothing reaches the origin before a governed
//! merge, and an intake whose second commit is refused, or whose job another
//! attempt or result ended, is retired. So is an older attempt's that a crash cut off before its
//! record, before a later attempt forks its own, and every unrecorded one
//! once the ledger closes its attempt or ends the job; the recorded one
//! each such retirement seals again, so a crash after the record cannot
//! leave its agent a grant there.
use crate::record::uploads::RunUploads;
use crate::record::{RunControl, RunState};
use worth_query_decl::lowering::{Declares, Entity, WorthAction, Writes};
use worth_query_decl::{EntityRef, PurposeId};
use worth_query_host::{Draft, GrantTarget, Stamp};
use worth_query_ops::{OpsGovernanceTxExt, OpsSessionExt, PlatformRecordGrant, PlatformSupply};

use crate::admit::{opened, Fence, SupplyWriter};
use crate::host::Inner;
use crate::intake_records::{hex, job_attempt, job_intake};

use crate::staging::{Intake, Intakes};
use crate::{
    Error, JobAdmission, JobAuthority, JobId, JobProgram, JobRun, StagingPolicy, WorthJob,
};

struct StagedSupply<'a, P: JobProgram, J: WorthJob, S, W> {
    intakes: &'a Intakes<P>,
    intake: &'a Intake,
    fence: &'a Fence<'a, J>,
    purpose: Option<PurposeId>,
    writer: &'a mut W,
    _marker: std::marker::PhantomData<fn(&S)>,
}

impl<P, J, S, W> PlatformSupply<P> for StagedSupply<'_, P, J, S, W>
where
    P: JobProgram + Declares<Entity, J::Answer>,
    J: WorthJob,
    S: WorthAction + Writes<J::Answer>,
    W: SupplyWriter<P, J, S>,
{
    type Answer = J::Answer;
    type Action = S;
    type Output = ();
    type Refusal = Error;

    fn row(&self) -> EntityRef<Self::Answer> {
        self.fence.row
    }

    fn apply(
        &mut self,
        d: &mut Draft<'_, P, Self::Action>,
        grant: &PlatformRecordGrant<P>,
    ) -> Result<(), Error> {
        if self.intakes.has_landed(self.intake)? {
            return Ok(());
        }
        if let Some(run) = opened(d, self.fence, grant)? {
            d.require(worth_query_host::Precondition::GrantStands {
                subject: self.intake.agent,
                target: GrantTarget::Branch(self.intake.branch),
                grant: self.intake.grant,
                purpose: self.purpose,
            })?;
            self.fence.supply(d, &run, grant, self.writer)?;
        }
        Ok(())
    }
}

impl<P: JobProgram> Inner<P> {
    /// Lands `writer` of the fenced attempt on its intake under `policy`,
    /// then ends the job quarantined there.
    pub(crate) fn quarantine<J: WorthJob, S, W>(
        &self,
        policy: StagingPolicy,
        fence: &Fence<'_, J>,
        writer: &mut W,
    ) -> Result<JobAdmission, Error>
    where
        P: Declares<Entity, J::Answer>,
        S: WorthAction + Writes<J::Answer>,
        W: SupplyWriter<P, J, S>,
    {
        let (token, attempt) = (fence.token, fence.attempt);
        self.intakes
            .require_quarantined(policy, token.agent(), token.origin())?;
        self.retire(policy, token.job(), |older| older < attempt.generation)?;
        let name = job_intake(policy, token.job(), attempt.generation, fence.digest);
        let intake = self
            .intakes
            .intake(policy, token.agent(), token.origin(), name)?;
        let acted = match self.stage::<J, S, W>(fence, &intake, writer) {
            Ok(()) => self.record(fence, &intake),
            // A retry that recorded this same result meanwhile closed the
            // intake to its agent, so only the job's record can say that the
            // refusal is that landing. When the agent's entire reply was
            // withheld, the record's own refusal is told instead.
            Err(error) => {
                let withheld = matches!(
                    &error,
                    Error::Home(host) if host.code() == "HOST_RELEASE_UNAVAILABLE"
                );
                match self.home.govern_read(|d| Self::pending(d, fence, &intake)) {
                    Ok(None) => Ok(None),
                    Err(current) if withheld => Err(current),
                    Ok(Some(_)) | Err(_) => Err(error),
                }
            }
        };
        if acted.is_err() {
            self.intakes
                .discard(policy, (intake.name(), intake.branch))?;
        }
        let admission = self.admitted(token, attempt, acted, Some(intake.branch))?;
        self.retire(policy, token.job(), |_| true)?;
        self.confirm_effect(token.effect());
        Ok(admission)
    }

    /// Retires `job`'s intakes of every attempt `attempts` picks, but the
    /// one its record names, which it seals: none of them lands any more.
    pub(crate) fn retire(
        &self,
        policy: StagingPolicy,
        job: JobId,
        attempts: impl Fn(u64) -> bool,
    ) -> Result<(), Error> {
        let id = format!("{}-a", hex(&job.to_bytes()));
        let picked = |intake: &str| job_attempt(intake).is_some_and(&attempts);
        self.intakes.sweep(policy, &id, picked)
    }

    /// [`Self::retire`] for a job of kind `J`, when `J` is staged.
    pub(crate) fn retire_staged<J: WorthJob>(
        &self,
        job: JobId,
        attempts: impl Fn(u64) -> bool,
    ) -> Result<(), Error> {
        match J::ADMISSION.staging()? {
            Some(policy) => self.retire(policy, job, attempts),
            None => Ok(()),
        }
    }

    /// The intake commit, at the intake's fork head; nothing when an
    /// earlier call's landed there already. The answer line lets the draft
    /// commit only on the head it opened at, so an intake found unmoved
    /// after that is still at its fork head when the commit lands.
    fn stage<J: WorthJob, S, W>(
        &self,
        fence: &Fence<'_, J>,
        intake: &Intake,
        writer: &mut W,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, J::Answer>,
        S: WorthAction + Writes<J::Answer>,
        W: SupplyWriter<P, J, S>,
    {
        let token = fence.token;
        let session = self.home.session(token.agent())?;
        let session = session.with_purpose(Some(J::PURPOSE));
        session.branches().switch(intake.branch)?;
        let purpose = Some(token.purpose());
        let acted = session.try_supply(
            &self.grant,
            StagedSupply {
                intakes: &self.intakes,
                intake,
                fence,
                purpose,
                writer,
                _marker: std::marker::PhantomData,
            },
        )?;
        acted.executed()?;
        Ok(())
    }

    /// Check the same job and authority for a read or the recording commit.
    fn pending<J: WorthJob, const WRITE: bool>(
        d: &mut worth_query_host::GovernanceTx<'_, P, WRITE>,
        fence: &Fence<'_, J>,
        intake: &Intake,
    ) -> Result<Option<JobRun>, Error> {
        let (token, attempt) = (fence.token, fence.attempt);
        let on = GrantTarget::Branch(intake.branch);
        d.require(worth_query_host::Precondition::Before(attempt.expires_at))?;
        let run = d
            .record::<JobRun>(&token.job().key()?)?
            .ok_or(Error::UnknownJob)?;
        run.validate_state()?;
        if run.replays(attempt, fence.digest) {
            return Ok(None);
        }
        run.require_live(attempt)?;
        let (question, row) = run.asked(token.effect(), false)?;
        d.require_effect_question(question, row)?;
        token.require_generation(d.require_current_effect(
            token.effect(),
            run.origin(),
            token.agent(),
            token.purpose(),
        )?)?;
        if let JobAuthority::Delegated { grant, target, .. } = fence.authority {
            d.require(worth_query_host::Precondition::GrantStands {
                subject: token.agent(),
                target,
                grant,
                purpose: Some(token.purpose()),
            })?;
        }
        d.require(worth_query_host::Precondition::GrantStands {
            subject: intake.agent,
            target: on,
            grant: intake.grant,
            purpose: Some(token.purpose()),
        })?;
        Ok(Some(run))
    }

    /// Settle only the home record. No branch head moves in this commit.
    fn record<J: WorthJob>(
        &self,
        fence: &Fence<'_, J>,
        intake: &Intake,
    ) -> Result<Option<Stamp>, Error> {
        let (fresh, receipt) = self.home.govern(|d| {
            let Some(mut run) = Self::pending(d, fence, intake)? else {
                return Ok::<_, Error>(false);
            };
            run.release_uploads(d)?;
            run.complete(fence.digest, Some(intake.branch))?;
            d.release_effect_inputs(fence.token.effect())?;
            d.put_record(run)?;
            Ok(true)
        })?;
        Ok(fresh.then(|| receipt.stamp()))
    }
}
