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
//! ended at its next status question. A staged job lands in two commits,
//! as [`crate::job_quarantine`] tells.
use worth_query_decl::{Action, Declares, Effect, WorthAction, Writes};
use worth_query_host::{Acted, BranchId, Derivation, Domain, Draft, PurposeId, Stamp};

use crate::host::Inner;
use crate::record::Attempt;
use crate::WorthJob;
use crate::{Error, JobAuthority, JobDispatch, JobHost, JobId, JobLeaseToken, JobProgram, JobRun};

/// A result that landed.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JobAdmission {
    pub job: JobId,
    pub origin: BranchId,
    pub attempt: u64,
    /// The admission commit's stamp; `None` when this call found the same
    /// attempt's same result already landed and landed nothing new.
    pub stamp: Option<Stamp>,
    /// The intake branch a staged result landed on; `None` on the origin.
    pub intake: Option<BranchId>,
}

/// What the checks before an admission found.
enum Gate {
    /// The attempt may land its result on the job's authority.
    Open(Attempt, JobAuthority),
    /// The attempt's same result already landed, on the origin or an intake.
    Landed(Attempt, Option<BranchId>),
}

/// What one admission commit is fenced on: the lease, the attempt it
/// holds and the job's authority, and the result's digest.
pub(crate) type Fence<'a> = (&'a JobLeaseToken, (&'a Attempt, JobAuthority), [u8; 32]);

impl<P: JobProgram> JobHost<P> {
    /// Admits `output` of the attempt `token` leased, through `admit`, in
    /// one commit of `J::Admit` as the job's agent acting for
    /// `J::PURPOSE`, which also ends the job completed. The same attempt
    /// presenting the same output again lands nothing and is answered with
    /// no stamp if the agent may still enter the origin. Any other result
    /// of an ended job is refused.
    ///
    /// Refused unless the lease is `J`'s and unexpired on the home clock
    /// until the commit seals, its attempt is the ledger's current claim and
    /// the job's live, unfenced attempt, and the job's authority stands
    /// until the commit seals: its agent active and, for a delegation, the
    /// grant standing for the agent and `J::PURPOSE` whatever other right
    /// the agent holds. An authority that no longer stands ends the job
    /// [`JobEnded`](Error::JobEnded) and lands nothing.
    ///
    /// A job of a [staged](crate::AdmissionMode::StagingBranch) kind lands
    /// on the intake branch its job, attempt and result name, under every
    /// fence above and its agent's grant on that intake, and then ends
    /// [`Quarantined`](crate::JobStatus::Quarantined) in the home under them
    /// all again; a retry after a crash between the two finishes the second
    /// and writes the result once. Refused with
    /// [`Error::StagingOverPrivileged`] while its agent holds a right on
    /// the origin beyond its quarantine, and with [`Error::StagingFull`] while
    /// the policy's intakes are all open. An intake whose job does not end
    /// quarantined on it is deleted again.
    pub fn complete_job<J: WorthJob>(
        &self,
        token: JobLeaseToken,
        output: &J::Output,
        mut admit: impl FnMut(
            &mut Draft<'_, P, J::Admit>,
            &J::Output,
            &crate::JobBlobs,
        ) -> Result<(), Error>,
    ) -> Result<JobAdmission, Error>
    where
        P: Declares<Action, J::Admit> + Declares<Effect, JobDispatch<J>>,
        J::Admit: Writes<JobRun>,
    {
        self.admit_result::<J>(
            token,
            worth_value::encode_column(output)?.as_bytes(),
            false,
            |draft, dispatch, tickets| {
                draft.check_admission(|work| {
                    J::admit_answer(dispatch.input(), output, tickets, work)
                })?;
                admit(draft, output, tickets)
            },
        )
    }

    pub(crate) fn admit_result<J: WorthJob>(
        &self,
        token: JobLeaseToken,
        encoded: &[u8],
        packed: bool,
        mut admit: impl FnMut(
            &mut Draft<'_, P, J::Admit>,
            &JobDispatch<J>,
            &crate::JobBlobs,
        ) -> Result<(), Error>,
    ) -> Result<JobAdmission, Error>
    where
        P: Declares<Action, J::Admit> + Declares<Effect, JobDispatch<J>>,
        J::Admit: Writes<JobRun>,
    {
        let staging = J::ADMISSION.staging()?;
        let limits = crate::JobLimits::of::<J>()?;
        let signed = token.family_limits() == limits.family;
        if !crate::kernel::completion_mode(signed, limits.family.is_some(), packed) {
            return Err(if signed {
                Error::PartsMismatch
            } else {
                Error::LeaseRefused
            });
        }
        let digest = output_digest(encoded, limits.max_completion_bytes)?;
        let kind = (J::DESTINATION, J::OPERATION);
        let (attempt, authority) = match self.0.gate(&token, kind, J::PURPOSE, digest)? {
            Gate::Open(attempt, authority) => (attempt, authority),
            Gate::Landed(attempt, intake) => {
                if let (Some(policy), Some(_)) = (staging, intake) {
                    self.0.retire(policy, token.job(), |_| true)?;
                }
                self.0.confirm_effect(token.effect());
                return Ok(answer(&token, &attempt, None, intake));
            }
        };
        let effect = self.home().effects().effect(token.effect())?;
        use worth_query_host::EffectPayload;
        let (EffectPayload::Inline(bytes) | EffectPayload::WithInputs(bytes, _)) =
            &effect.intent().payload
        else {
            return Err(Error::Corrupt);
        };
        let message: JobDispatch<J> =
            worth_value::decode_admitted(bytes.as_bytes(), worth_value::DecodeBudget::STORED)?;
        let fence = (&token, (&attempt, authority), digest);
        let mut admit = |d: &mut Draft<'_, P, J::Admit>, run: &JobRun| {
            let tickets = crate::JobBlobs::read(run)?;
            if message.job() != token.job()
                || !run.matches_dispatch::<J>(message.job(), message.input())?
            {
                return Err(Error::JobEnded);
            }
            admit(d, &message, &tickets)?;
            Ok(d.settle_uploads(&tickets.tickets())?)
        };
        let Some(policy) = staging else {
            let acted = self.0.land::<J>(fence, &mut admit).and_then(|acted| {
                let (fresh, committed) = acted.executed()?;
                Ok(fresh.then(|| committed.stamp()))
            });
            let admission = self.0.admitted(&token, &attempt, acted, None)?;
            self.0.confirm_effect(token.effect());
            return Ok(admission);
        };
        self.0.quarantine::<J>(policy, fence, &mut admit)
    }
}

impl<P: JobProgram> Inner<P> {
    /// The admission commit of `J` on the origin, as the job's agent for
    /// `J::PURPOSE`.
    fn land<J: WorthJob>(
        &self,
        (token, (attempt, authority), digest): Fence<'_>,
        admit: &mut impl FnMut(&mut Draft<'_, P, J::Admit>, &JobRun) -> Result<(), Error>,
    ) -> Result<Acted<bool>, Error>
    where
        P: Declares<Action, J::Admit>,
        J::Admit: Writes<JobRun>,
    {
        let session = self.home.session(token.agent())?;
        let session = session.with_purpose(Some(J::PURPOSE));
        session.branches().switch(token.origin())?;
        <<J::Admit as WorthAction>::Basis as crate::basis::AdmissionBasis<J::Admit>>::direct(
            &session,
            |d| {
                let Some(mut run) = opened(d, token, (attempt, authority), digest)? else {
                    return Ok(false);
                };
                admit(d, &run)?;
                run.complete(digest, None)?;
                d.put_record(run)?;
                Ok(true)
            },
        )
    }
}

/// The job's record as the admission commit reads it, once the lease is
/// required unexpired, the attempt live, its dispatch, which the origin sent,
/// live in the effect ledger and a named delegation standing for the
/// agent and the lease's purpose, each until the commit seals; `None` when
/// a racing admission of the attempt landed this same result first, and
/// refused when it landed another. The agent's own standing is the
/// action's: every action fences its actor's, whatever it writes.
pub(crate) fn opened<P: JobProgram, A: WorthAction + Writes<JobRun>>(
    d: &mut Draft<'_, P, A>,
    token: &JobLeaseToken,
    (attempt, authority): (&Attempt, JobAuthority),
    digest: [u8; 32],
) -> Result<Option<JobRun>, Error> {
    d.require_before(attempt.expires_at)?;
    let key = token.job().key()?;
    let run = d.record::<JobRun>(&key)?.ok_or(Error::UnknownJob)?;
    run.validate_state()?;
    if run.replays(attempt, digest) {
        return Ok(None);
    }
    run.require_live(attempt)?;
    d.require_effect_question(run.question(token.effect(), false)?)?;
    token.require_generation(d.require_current_effect(token.effect(), run.origin())?)?;
    if let JobAuthority::Delegated { grant, target, .. } = authority {
        d.require_grant_stands(token.agent(), target, grant, Some(token.purpose()))?;
    }
    Ok(Some(run))
}

fn output_digest(encoded: &[u8], limit: usize) -> Result<[u8; 32], Error> {
    if encoded.len() > limit {
        return Err(Error::BodyTooLarge);
    }
    Ok(Derivation::new(Domain::Effect)
        .fixed(b"worth.jobs.result\0")
        .fixed(encoded)
        .finish())
}

pub(crate) fn answer(
    token: &JobLeaseToken,
    attempt: &Attempt,
    stamp: Option<Stamp>,
    intake: Option<BranchId>,
) -> JobAdmission {
    JobAdmission {
        job: token.job(),
        origin: token.origin(),
        attempt: attempt.generation,
        stamp,
        intake,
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
        let attempt = self.attempt(token)?;
        let run = self.run(token.job())?;
        let authority = run.authority()?;
        if run.origin() != token.origin()
            || run.kind() != kind
            || authority.agent() != token.agent()
        {
            return Err(Error::LeaseRefused);
        }
        if run.replays(&attempt, digest) {
            // A receipt acknowledges the earlier publication. Reading the
            // question here would disclose subsequent edits to the supplier.
            let agent = self
                .home
                .session(token.agent())?
                .with_purpose(Some(purpose));
            let entered = agent.branches().switch(token.origin()).is_ok();
            if !worth_query_host::job_access(true, entered, None) {
                return Err(Error::JobEnded);
            }
            return Ok(Gate::Landed(attempt, run.intake()));
        }
        run.require_live(&attempt)?;
        if run.effect() != token.effect() {
            return Err(Error::LeaseRefused);
        }
        let effect = self.home.effects().effect(token.effect())?;
        if effect.origin() != token.origin() {
            return Err(Error::LeaseRefused);
        }
        if effect.disposition().parked() || effect.state().is_terminal() {
            return Err(Error::JobEnded);
        }
        if effect.generation() != token.attempt() {
            return Err(Error::StaleAttempt);
        }
        let access = self.home.govern_read(|g| {
            g.require_current_effect(token.effect(), run.origin(), token.agent(), token.purpose())
        });
        match access.map_err(Error::from) {
            Ok(_) => Ok(Gate::Open(attempt, authority)),
            Err(refused) => self.refused(token.job(), &attempt, refused),
        }
    }

    /// What the admission commit came to: a result it landed, or the same
    /// result a racing admission of the attempt landed first. A lease
    /// expiring before the commit seals refuses it, and a dispatch the
    /// ledger settled or parked meanwhile ends it; a right refused in the
    /// commit, where an agent's deactivation or a delegation's revocation
    /// or lapse racing it is decided, ends the job refused.
    pub(crate) fn admitted(
        &self,
        token: &JobLeaseToken,
        attempt: &Attempt,
        acted: Result<Option<Stamp>, Error>,
        intake: Option<BranchId>,
    ) -> Result<JobAdmission, Error> {
        // A question withdrawn at seal has the same terminal disposition
        // as one withdrawn at open. Settlement checks the attempt again.
        match acted {
            Ok(stamp) => Ok(answer(token, attempt, stamp, intake)),
            Err(refused) => self.refused(token.job(), attempt, refused),
        }
    }

    /// Reports the job's dispatch effect confirmed immediately after the
    /// completion commit; probes remain the crash-recovery path.
    pub(crate) fn confirm_effect(&self, effect_id: u64) {
        if let Ok(record) = self.home.effects().effect(effect_id) {
            let key = record.intent().key(self.home.home_id());
            drop(self.home.effects().confirm_effect(effect_id, &key));
        }
    }

    /// Answers `refused`, first ending the job when its authority no longer
    /// stands.
    fn refused<R>(&self, job: JobId, attempt: &Attempt, refused: Error) -> Result<R, Error> {
        if refused.withdrawn() {
            self.refuse(job, attempt)?;
        }
        Err(refused.worker_refusal())
    }
}
