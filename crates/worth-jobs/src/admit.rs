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
//! ended at its next status question. The answer row the commit writes is
//! judged there too, at the head it lands on. A staged job lands in two commits,
//! as [`crate::job_quarantine`] tells.
use crate::record::{RunControl, RunState};
use worth_id::Domain;
use worth_query_decl::{
    Declares, Derivation, Effect, Entity, EntityRef, PurposeId, WorthAction, Writes,
};
use worth_query_host::{BranchId, Draft, RefusalKind, Stamp};
use worth_query_ops::{
    EffectPayload, OpsDraftExt, OpsGovernanceTxExt, OpsHome, OpsSessionExt, PlatformRecordGrant,
    Supplying,
};

use worth_value::RawBytes;

use crate::host::Inner;
use crate::record::Attempt;

use crate::supply::SupplyAnswer;
use crate::uploads::JobBlobs;
use crate::{
    Error, JobAuthority, JobDispatch, JobHost, JobId, JobLeaseToken, JobProgram, JobRun, ValueOf,
    WorthJob,
};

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

/// What one admission commit is fenced on.
pub(crate) struct Fence<'a, J: WorthJob> {
    pub token: &'a JobLeaseToken,
    pub attempt: &'a Attempt,
    pub authority: JobAuthority,
    /// The result's digest.
    pub digest: [u8; 32],
    /// The question the effect ledger dispatched.
    pub message: &'a JobDispatch<J>,
    pub row: EntityRef<J::Answer>,
}

impl<P: JobProgram> JobHost<P> {
    /// Supplies `value` as the answer the attempt `token` leased was asked
    /// for, in one commit as the job's agent acting for `J::PURPOSE`, which
    /// also ends the job completed. The same attempt presenting the same
    /// value again lands nothing and is answered with no stamp if the agent
    /// may still enter the origin. Any other result of an ended job is
    /// refused.
    ///
    /// Refused unless the lease is `J`'s and unexpired on the home clock
    /// until the commit seals, its attempt is the ledger's current claim and
    /// the job's live, unfenced attempt, and the job's authority stands
    /// until the commit seals: its agent active and, for a delegation, the
    /// grant standing for the agent and `J::PURPOSE` whatever other right
    /// the agent holds. The question must stand at the very head the commit
    /// lands on: one that was edited since, even back to the same content,
    /// was withdrawn, or whose asker or agent may no longer see all it read
    /// is told [`JobEnded`](Error::JobEnded) like any other ended job.
    ///
    /// The home's check of the answer judges the value first. One it refuses
    /// lands nothing and ends the job: the worker is told
    /// [`AnswerRefused`](Error::AnswerRefused), the requester the typed
    /// reason ([`Self::refusal`]). A check stopped by its budget leaves the
    /// job as it was.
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
    pub fn complete<J: WorthJob>(
        &self,
        token: JobLeaseToken,
        value: &ValueOf<J>,
    ) -> Result<JobAdmission, Error>
    where
        P: Declares<Effect, JobDispatch<J>> + Declares<Entity, J::Answer>,
    {
        self.admit_result::<J, SupplyAnswer<J>>(
            token,
            worth_value::encode_column(value)?.as_bytes(),
            false,
            |draft, open, _| {
                Ok(draft.supply_answer(&self.0.grant, open, value, RawBytes::from_array(&[]))?)
            },
        )
    }

    /// Admits a result whose bytes are `encoded` through platform action
    /// `S`; `write` supplies the opened question from the attempt's custody.
    pub(crate) fn admit_result<J: WorthJob, S>(
        &self,
        token: JobLeaseToken,
        encoded: &[u8],
        packed: bool,
        mut write: impl FnMut(
            &mut Draft<'_, P, S>,
            Supplying<J::Answer>,
            &JobBlobs,
        ) -> Result<(), Error>,
    ) -> Result<JobAdmission, Error>
    where
        P: Declares<Effect, JobDispatch<J>> + Declares<Entity, J::Answer>,
        S: WorthAction + Writes<J::Answer>,
    {
        let staging = J::ADMISSION.staging()?;
        let limits = crate::JobLimits::of::<P, J>()?;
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
        let effect = OpsHome::new(self.home()).effect(token.effect())?;
        let (EffectPayload::Inline(bytes) | EffectPayload::WithInputs(bytes, _)) =
            &effect.intent().payload
        else {
            return Err(Error::Corrupt);
        };
        let message: JobDispatch<J> =
            worth_value::decode_admitted(bytes.as_bytes(), worth_value::DecodeBudget::STORED)?;
        let row = self.0.run(token.job())?.answer_row()?;
        let fence = Fence {
            token: &token,
            attempt: &attempt,
            authority,
            digest,
            message: &message,
            row: EntityRef::new(row)?,
        };
        let Some(policy) = staging else {
            let landed = self.0.land::<J, S>(&fence, &mut write);
            let admission = self.0.admitted(&token, &attempt, landed, None)?;
            self.0.confirm_effect(token.effect());
            return Ok(admission);
        };
        self.0.quarantine::<J, S>(policy, &fence, &mut write)
    }
}

impl<P: JobProgram> Inner<P> {
    /// The admission commit of `J` on the origin, as the job's agent for
    /// `J::PURPOSE`; `None` when the same result had already landed.
    fn land<J: WorthJob, S>(
        &self,
        fence: &Fence<'_, J>,
        write: &mut impl FnMut(
            &mut Draft<'_, P, S>,
            Supplying<J::Answer>,
            &JobBlobs,
        ) -> Result<(), Error>,
    ) -> Result<Option<Stamp>, Error>
    where
        P: Declares<Entity, J::Answer>,
        S: WorthAction + Writes<J::Answer>,
    {
        let session = self.home.session(fence.token.agent())?;
        let session = session.with_purpose(Some(J::PURPOSE));
        session.branches().switch(fence.token.origin())?;
        let acted = session.try_supply::<J::Answer, S, _, Error>(&self.grant, fence.row, |d| {
            let Some(mut run) = opened(d, fence, &self.grant)? else {
                return Ok(false);
            };
            fence.supply(d, &run, &self.grant, write)?;
            run.complete(fence.digest, None)?;
            d.put_platform_record(&self.grant, run)?;
            Ok(true)
        })?;
        let (fresh, committed) = acted.executed()?;
        Ok(fresh.then(|| committed.stamp()))
    }
}

impl<J: WorthJob> Fence<'_, J> {
    /// Opens the asked question on `d`'s own head and supplies it from
    /// `run`'s custody, every upload of which it spends or releases.
    pub(crate) fn supply<P, S>(
        &self,
        d: &mut Draft<'_, P, S>,
        run: &JobRun,
        grant: &PlatformRecordGrant<P>,
        write: &mut impl FnMut(
            &mut Draft<'_, P, S>,
            Supplying<J::Answer>,
            &JobBlobs,
        ) -> Result<(), Error>,
    ) -> Result<(), Error>
    where
        P: JobProgram + Declares<Entity, J::Answer>,
        S: WorthAction + Writes<J::Answer>,
    {
        let custody = JobBlobs::read(run)?;
        let open = d.supplying(grant, self.row)?;
        // The worker was told what the ledger sent. It answers only the
        // question the row still asks.
        if self.message.job() != self.token.job()
            || self.message.asked() != open.question()
            || !run.matches_dispatch::<J>(self.token.job(), open.question())?
        {
            return Err(Error::JobEnded);
        }
        write(d, open, &custody)?;
        Ok(d.settle_uploads(&custody.tickets())?)
    }
}

/// The job's record as the admission commit reads it, once the lease is
/// required unexpired, the attempt live, its dispatch, which the origin sent,
/// live in the effect ledger and a named delegation standing for the
/// agent and the lease's purpose, each until the commit seals; `None` when
/// a racing admission of the attempt landed this same result first, and
/// refused when it landed another. The agent's own standing is the
/// action's: every action fences its actor's, whatever it writes.
pub(crate) fn opened<P: JobProgram, S: WorthAction, J: WorthJob>(
    d: &mut Draft<'_, P, S>,
    fence: &Fence<'_, J>,
    grant: &PlatformRecordGrant<P>,
) -> Result<Option<JobRun>, Error> {
    let (token, attempt) = (fence.token, fence.attempt);
    d.require_before(attempt.expires_at)?;
    let key = token.job().key()?;
    let run = d
        .platform_record::<JobRun>(grant, &key)?
        .ok_or(Error::UnknownJob)?;
    run.validate_state()?;
    if run.replays(attempt, fence.digest) {
        return Ok(None);
    }
    run.require_live(attempt)?;
    let (question, row) = run.asked(token.effect(), false)?;
    d.require_effect_question(question, row)?;
    token.require_generation(d.require_current_effect(token.effect(), run.origin())?)?;
    if let JobAuthority::Delegated { grant, target, .. } = fence.authority {
        d.require_grant_stands(token.agent(), target, grant, Some(token.purpose()))?;
    }
    Ok(Some(run))
}

/// Whether `error` says the caller may not enter a branch, or that it is
/// gone, rather than that the home could not tell.
fn denies_entry(error: &worth_query_host::Error) -> bool {
    matches!(
        error.refusal_kind(),
        RefusalKind::Authz | RefusalKind::NotFound
    )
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
            // Only a denial may read as an ended job. A home that cannot
            // read its own storage says so, and the worker tries again.
            let entered = match agent.branches().switch(token.origin()) {
                Ok(()) => true,
                Err(error) if denies_entry(&error) => false,
                Err(fault) => return Err(fault.into()),
            };
            if !worth_query_ops::job_access(true, entered, None) {
                return Err(Error::JobEnded);
            }
            return Ok(Gate::Landed(attempt, run.intake()));
        }
        run.require_live(&attempt)?;
        if run.effect() != token.effect() {
            return Err(Error::LeaseRefused);
        }
        let effect = OpsHome::new(&self.home).effect(token.effect())?;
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
        let ops = OpsHome::new(&self.home);
        if let Ok(record) = ops.effect(effect_id) {
            let key = record.intent().key(self.home.home_id());
            drop(ops.confirm_effect(effect_id, &key));
        }
    }

    /// Answers `refused`, first ending the job when its value was judged
    /// wrong or its question or authority no longer stands. A stop or a
    /// storage fault decides neither, so the attempt may try again.
    fn refused<R>(&self, job: JobId, attempt: &Attempt, refused: Error) -> Result<R, Error> {
        if let Error::Home(host) = &refused
            && let Some(refusal) = host.answer_refusal_bytes()
        {
            self.refuse(job, attempt, Some(refusal))?;
        } else if refused.withdrawn() {
            self.refuse(job, attempt, None)?;
        }
        Err(refused.worker_refusal())
    }
}
