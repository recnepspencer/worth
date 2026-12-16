//! Fenced admission: a worker's result lands only while its lease is the
//! job's live attempt, its authority still stands on the home clock, and
//! no result of the job landed before. The job's record, which no undo,
//! checkout or fork rewinds, is read and ended in the admission's own
//! commit, which also requires, each until it seals, the lease unexpired,
//! the job's dispatch live in the effect ledger, its agent active and a
//! named delegation standing: a second result, a racing fence or reissue,
//! a settled or parked dispatch, a revocation or a deactivation moves what
//! that commit read, so at most one result of a job ever lands, and only
//! on authority that stood when it did. The effect ledger learns the job
//! ended at its next status question.
use worth_query_decl::{Action, Declares, Effect, WorthAction, Writes};
use worth_query_host::{
    Acted, Derivation, Domain, Draft, Error as HomeError, PurposeId, RefusalKind, Run, Stamp,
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

/// The refusal of `Draft::require_effect_live`: the dispatch is settled
/// or parked, so the job ended as the ledger sees it.
const EFFECT_CLOSED: &str = "REL_EFFECT_CLOSED";

/// What the checks before an admission found.
enum Gate {
    /// The attempt may land its result on the job's authority.
    Open(Attempt, JobAuthority),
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
    /// Refused unless the lease is `J`'s and unexpired on the home clock
    /// until the commit seals, its attempt is the ledger's current claim and
    /// the job's live, unfenced attempt, and the job's authority stands
    /// until the commit seals: its agent active and, for a delegation, the
    /// grant standing for the agent and `J::PURPOSE` whatever other right
    /// the agent holds. An authority that no longer stands ends the job
    /// [`RefusedAuthority`](Error::RefusedAuthority) and lands nothing.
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
        let kind = (J::DESTINATION, J::OPERATION);
        let (attempt, authority) = match self.0.gate(&token, kind, J::PURPOSE, digest)? {
            Gate::Open(attempt, authority) => (attempt, authority),
            Gate::Landed(attempt) => return Ok(landed(&token, &attempt, None)),
        };
        let session = self.0.home.session(token.agent()).map_err(Error::from);
        let acted = session.and_then(|session| {
            let session = session.with_purpose(Some(J::PURPOSE));
            session.try_act::<J::Admit, _, Error>(Run::Fresh, token.agent(), None, |d| {
                let Some(mut run) = opened(d, &token, (&attempt, authority), digest)? else {
                    return Ok(false);
                };
                admit(d, output)?;
                run.complete(digest)?;
                d.put_record(run)?;
                Ok(true)
            })
        });
        self.0.admitted(&token, &attempt, acted)
    }
}

/// The job's record as the admission commit reads it, once the lease is
/// required unexpired, the attempt live, its dispatch live in the effect
/// ledger and a named delegation standing for the agent and the lease's
/// purpose, each until the commit seals; `None` when a racing admission of
/// the attempt landed this same result first, and refused when it landed
/// another. The agent's own standing is the action's: every action fences
/// its actor's, whatever it writes.
fn opened<P: JobProgram, A: WorthAction>(
    d: &mut Draft<'_, P, A>,
    token: &JobLeaseToken,
    (attempt, authority): (&Attempt, JobAuthority),
    digest: [u8; 32],
) -> Result<Option<JobRun>, Error> {
    d.require_before(attempt.expires_at)?;
    let key = token.job().key()?;
    let run = d.record::<JobRun>(&key)?.ok_or(Error::UnknownJob)?;
    if run.completed_by(attempt) {
        return match run.landed(digest) {
            true => Ok(None),
            false => Err(Error::JobEnded),
        };
    }
    run.require_live(attempt)?;
    d.require_effect_live(token.effect())?;
    if let JobAuthority::Delegated { grant, target, .. } = authority {
        d.require_grant_stands(token.agent(), target, grant, Some(token.purpose()))?;
    }
    Ok(Some(run))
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
    /// stale worker is told: the lease's kind, purpose and expiry, the
    /// job's record, then the ledger's claim. The admission commit decides
    /// the lease's expiry again, the job's record and its authority, each
    /// until it seals; a replay of a landed result commits nothing, so this
    /// expiry check is what refuses a late one.
    fn gate(
        &self,
        token: &JobLeaseToken,
        kind: (u64, u64),
        purpose: PurposeId,
        digest: [u8; 32],
    ) -> Result<Gate, Error> {
        if token.kind() != kind || token.purpose() != purpose {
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
        if effect.disposition().parked() || effect.state().is_terminal() {
            return Err(Error::JobEnded);
        }
        if effect.generation() != token.attempt() {
            return Err(Error::StaleAttempt);
        }
        Ok(Gate::Open(attempt, authority))
    }

    /// What the admission commit came to: a result it landed, or the same
    /// result a racing admission of the attempt landed first. A lease
    /// expiring before the commit seals refuses it, and a dispatch the
    /// ledger settled or parked meanwhile ends it; a right refused in the
    /// commit, where an agent's deactivation or a delegation's revocation
    /// or lapse racing it is decided, ends the job refused.
    fn admitted(
        &self,
        token: &JobLeaseToken,
        attempt: &Attempt,
        acted: Result<Acted<bool>, Error>,
    ) -> Result<JobAdmission, Error> {
        match acted {
            Ok(acted) => {
                let (fresh, committed) = acted.executed()?;
                let stamp = fresh.then(|| committed.stamp());
                Ok(landed(token, attempt, stamp))
            }
            Err(Error::Home(HomeError::LeaseChanged)) => Err(Error::LeaseExpired),
            Err(Error::Home(error)) if error.spec().code == EFFECT_CLOSED => Err(Error::JobEnded),
            Err(Error::Home(error)) if error.kind() == RefusalKind::Authz => {
                self.refuse(token.job(), attempt)?;
                Err(Error::RefusedAuthority)
            }
            Err(error) => Err(error),
        }
    }
}
