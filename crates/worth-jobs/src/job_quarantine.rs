//! Quarantined admission of a staged job, in two commits, since a fork may
//! change no home record. The first runs on the intake branch the job's
//! attempt and result name, as the job's agent for its purpose, only at
//! the intake's fork head: it requires every fence of a direct admission,
//! the dispatch `MAIN` sent live included, and the agent's grant on the
//! intake, and writes the result's rows there. The second, on `MAIN` as
//! the jobs service, requires them all again with the agent active and its
//! intake grant standing, and ends the job quarantined on that intake. A
//! retry after a crash between them finds the intake ahead of its fork and
//! goes straight to the second; a racing retry that loses the first meets
//! a moved head and does the same, so the result is written once. Nothing
//! reaches `MAIN` before a governed merge, and an intake whose second
//! commit is refused, or whose job another attempt or result ended, is
//! retired. So is an older attempt's that a crash cut off before its
//! record, before a later attempt forks its own, and every unrecorded one
//! once the ledger closes its attempt or ends the job; the recorded one
//! each such retirement seals again, so a crash after the record cannot
//! leave its agent a grant there.
use worth_query_decl::{Action, Declares, Writes};
use worth_query_host::{Acted, Draft, GrantTarget, Run};

use crate::admit::{opened, Fence};
use crate::host::Inner;
use crate::intake_records::{hex, job_attempt, job_intake};
use crate::staging::Intake;
use crate::{Error, JobAdmission, JobId, JobProgram, JobRun, SettleJob, StagingPolicy, WorthJob};

impl<P: JobProgram> Inner<P> {
    /// Lands `admit` of the fenced attempt on its intake under `policy`,
    /// then ends the job quarantined there.
    pub(crate) fn quarantine<J: WorthJob>(
        &self,
        policy: StagingPolicy,
        fence: Fence<'_>,
        admit: &mut impl FnMut(&mut Draft<'_, P, J::Admit>) -> Result<(), Error>,
    ) -> Result<JobAdmission, Error>
    where
        P: Declares<Action, J::Admit>,
        J::Admit: Writes<JobRun>,
    {
        let (token, (attempt, _), digest) = fence;
        self.intakes.require_quarantined(policy, token.agent())?;
        self.retire(policy, token.job(), |older| older < attempt.generation)?;
        let name = job_intake(policy, token.job(), attempt.generation, digest);
        let intake = self.intakes.intake(policy, token.agent(), name)?;
        let acted = self
            .stage::<J>(fence, &intake, admit)
            .and_then(|()| self.record(fence, &intake));
        if acted.is_err() {
            self.intakes
                .discard(policy, (intake.name(), intake.branch))?;
        }
        let admission = self.admitted(token, attempt, acted, Some(intake.branch))?;
        self.retire(policy, token.job(), |_| true)?;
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
    /// earlier call's landed there already.
    fn stage<J: WorthJob>(
        &self,
        (token, (attempt, authority), digest): Fence<'_>,
        intake: &Intake,
        admit: &mut impl FnMut(&mut Draft<'_, P, J::Admit>) -> Result<(), Error>,
    ) -> Result<(), Error>
    where
        P: Declares<Action, J::Admit>,
    {
        let session = self.home.session(token.agent())?;
        let session = session.with_purpose(Some(J::PURPOSE));
        session.branches().switch(intake.branch)?;
        let on = GrantTarget::Branch(intake.branch);
        self.intakes.at_fork_head(intake, &session, |expected| {
            let purpose = Some(token.purpose());
            let agent = token.agent();
            session
                .try_act_expected::<J::Admit, _, Error>(expected, agent, None, |d| {
                    if opened(d, token, (attempt, authority), digest)?.is_some() {
                        d.require_grant_stands(intake.agent, on, intake.grant, purpose)?;
                        admit(d)?;
                    }
                    Ok(())
                })
                .map(drop)
        })
    }

    /// The commit on `MAIN` that ends the job quarantined on `intake`,
    /// under every fence again; `false` when an earlier call's did.
    fn record(
        &self,
        (token, (attempt, authority), digest): Fence<'_>,
        intake: &Intake,
    ) -> Result<Acted<bool>, Error> {
        let session = self.home.session(self.service)?;
        let on = GrantTarget::Branch(intake.branch);
        session.try_act::<SettleJob, _, Error>(Run::Fresh, self.service, None, |d| {
            let Some(mut run) = opened(d, token, (attempt, authority), digest)? else {
                return Ok(false);
            };
            d.require_principal_active(token.agent())?;
            d.require_grant_stands(intake.agent, on, intake.grant, Some(token.purpose()))?;
            run.complete(digest, Some(intake.branch))?;
            d.put_record(run)?;
            Ok(true)
        })
    }
}
