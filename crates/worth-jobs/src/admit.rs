//! Fenced admission: a worker's result lands only while its lease is the
//! job's live attempt, its authority still stands on the home clock, and
//! no result of the job landed before. The job's record, which no undo,
//! checkout or fork rewinds, is read and ended in the admission's own
//! commit: a second result, a racing fence or a racing reissue moves what
//! that commit read, so at most one result of a job ever lands. The
//! effect ledger learns the job ended at its next status question.
use worth_query_decl::{Action, Declares, Effect, Writes};
use worth_query_host::{
    Acted, Derivation, Domain, Draft, Error as HomeError, PrincipalStatus, RefusalKind, Run, Stamp,
};

use crate::host::Inner;
use crate::record::Attempt;
use crate::WorthJob;
use crate::{Error, JobAuthority, JobDispatch, JobHost, JobId, JobLeaseToken, JobProgram, JobRun};

/// A result that landed.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JobAdmission {
    pub job: JobId,
    pub attempt: u64,
    /// The admission commit's stamp; `None` when this call found the same
    /// attempt's same result already landed and landed nothing new.
    pub stamp: Option<Stamp>,
}

/// What the checks before an admission found.
enum Gate {
    /// The attempt may land its result.
    Open(Attempt),
    /// The attempt's same result already landed.
    Landed(Attempt),
}

impl<P: JobProgram> JobHost<P> {
    /// Admits `output` of the attempt `token` leased, through `admit`, in
    /// one commit of `J::Admit` as the job's agent acting for
    /// `J::PURPOSE`, which also ends the job completed. The same attempt
    /// presenting the same output again lands nothing and is answered with
    /// no stamp; any other result of an ended job is refused.
    ///
    /// Refused unless the lease is `J`'s and unexpired on the home clock,
    /// its attempt is the ledger's current claim and the job's live,
    /// unfenced attempt, and the job's authority still stands. An authority
    /// that no longer stands ends the job [`RefusedAuthority`](Error::RefusedAuthority)
    /// and lands nothing.
    pub fn complete_job<J: WorthJob>(
        &self,
        token: JobLeaseToken,
        output: &J::Output,
        mut admit: impl FnMut(&mut Draft<'_, P, J::Admit>, &J::Output) -> Result<(), Error>,
    ) -> Result<JobAdmission, Error>
    where
        P: Declares<Action, J::Admit> + Declares<Effect, JobDispatch<J>>,
        J::Admit: Writes<JobRun>,
    {
        J::ADMISSION.require_direct()?;
        let digest = output_digest(worth_value::encode_column(output)?.as_bytes());
        let attempt = match self
            .0
            .gate(&token, (J::DESTINATION, J::OPERATION), digest)?
        {
            Gate::Open(attempt) => attempt,
            Gate::Landed(attempt) => return Ok(landed(&token, &attempt, None)),
        };
        let key = token.job().key()?;
        let session = self.0.home.session(token.agent())?;
        let acted = session
            .with_purpose(Some(J::PURPOSE))
            .try_act::<J::Admit, _, Error>(Run::Fresh, token.agent(), None, |d| {
                d.require_before(attempt.expires_at)?;
                let mut run = d.record::<JobRun>(&key)?.ok_or(Error::UnknownJob)?;
                run.require_live(&attempt)?;
                admit(d, output)?;
                run.complete(digest)?;
                Ok(d.put_record(run)?)
            });
        self.0.admitted(&token, &attempt, acted)
    }
}

fn output_digest(output: &[u8]) -> [u8; 32] {
    Derivation::new(Domain::Effect)
        .fixed(b"worth.jobs.result\0")
        .fixed(output)
        .finish()
}

fn landed(token: &JobLeaseToken, attempt: &Attempt, stamp: Option<Stamp>) -> JobAdmission {
    JobAdmission {
        job: token.job(),
        attempt: attempt.generation,
        stamp,
    }
}

impl<P: JobProgram> Inner<P> {
    /// Every check an admission makes before it drafts, in the order a
    /// stale worker is told: the lease's kind and expiry, the job's record,
    /// the ledger's claim, then the job's authority. The admission commit
    /// fences the lease's expiry again at its seal, and the agent's own
    /// rights in its writes; a replay of a landed result commits nothing,
    /// so this expiry check is what refuses a late one.
    fn gate(
        &self,
        token: &JobLeaseToken,
        kind: (u64, u64),
        digest: [u8; 32],
    ) -> Result<Gate, Error> {
        if token.kind() != kind {
            return Err(Error::LeaseRefused);
        }
        if token.expires_at().is_expired_at(self.now()?) {
            return Err(Error::LeaseExpired);
        }
        let attempt = Attempt {
            generation: token.attempt(),
            expires_at: token.expires_at(),
        };
        let run = self.run(token.job())?;
        let authority = run.authority()?;
        if run.kind() != kind || authority.agent() != token.agent() {
            return Err(Error::LeaseRefused);
        }
        if run.completed_by(&attempt) {
            return match run.landed(digest) {
                true => Ok(Gate::Landed(attempt)),
                false => Err(Error::JobEnded),
            };
        }
        run.require_live(&attempt)?;
        if run.effect() != token.effect() {
            return Err(Error::LeaseRefused);
        }
        let effect = self.home.effects().effect(token.effect())?;
        if effect.generation() != token.attempt() || effect.state().is_terminal() {
            return Err(Error::StaleAttempt);
        }
        if !self.stands(&authority)? {
            self.refuse(token.job(), &attempt)?;
            return Err(Error::RefusedAuthority);
        }
        Ok(Gate::Open(attempt))
    }

    /// What the admission commit came to. A lease expiring before the
    /// commit seals refuses it; a right refused in the commit, where a
    /// revocation racing it is decided, ends the job refused.
    fn admitted(
        &self,
        token: &JobLeaseToken,
        attempt: &Attempt,
        acted: Result<Acted<()>, Error>,
    ) -> Result<JobAdmission, Error> {
        match acted {
            Ok(acted) => {
                let ((), committed) = acted.executed()?;
                Ok(landed(token, attempt, Some(committed.stamp())))
            }
            Err(Error::Home(HomeError::LeaseChanged)) => Err(Error::LeaseExpired),
            Err(Error::Home(error)) if error.kind() == RefusalKind::Authz => {
                self.refuse(token.job(), attempt)?;
                Err(Error::RefusedAuthority)
            }
            Err(error) => Err(error),
        }
    }

    /// Whether `authority` still stands on the home clock: its agent is
    /// active and, for a delegation, the named grant is the agent's and
    /// stands as [`Governance::grant_stands`](worth_query_host::Governance::grant_stands)
    /// decides, every grant above it and every grantor included.
    fn stands(&self, authority: &JobAuthority) -> Result<bool, Error> {
        let g = self.home.governance();
        if g.principal_status(authority.agent())? != PrincipalStatus::Active {
            return Ok(false);
        }
        let JobAuthority::Delegated {
            agent,
            grant,
            target,
        } = *authority
        else {
            return Ok(true);
        };
        let held = g
            .list_grants(target)?
            .into_iter()
            .find(|held| held.id() == grant);
        Ok(held.is_some_and(|held| held.subject() == agent) && g.grant_stands(target, grant)?)
    }
}
