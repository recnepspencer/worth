//! Worker operations share a tracked lease and authority check.
use crate::lease::LeaseTerms;
use crate::record::{RunControl, RunState};
use crate::JobProgress;
use crate::{
    Error, JobAuthority, JobHost, JobId, JobLeaseToken, JobProgram, JobRun, JobStatus,
    SignedJobLease,
};
use worth_query_decl::{Ability, EntityId, Timestamp};
use worth_query_host::{GovernanceTx, RefusalKind};
use worth_query_ops::{EffectStanding, OpsGovernanceTxExt};

/// A cancellation never extends the worker's time to stop.
#[derive(Debug)]
pub enum Heartbeat {
    Renewed(SignedJobLease),
    Cancelling,
}

fn require_requester<P: worth_query_decl::lowering::ProgramScope, const WRITE: bool>(
    run: &JobRun,
    d: &mut GovernanceTx<'_, P, WRITE>,
    caller: EntityId,
) -> Result<(), Error> {
    if run.requester()? != caller {
        return Err(Error::UnknownJob);
    }
    for ability in [Ability::Enter, Ability::Read] {
        d.require_branch_right(caller, run.origin(), ability)
            .map_err(|error| {
                if matches!(error.kind(), RefusalKind::Authz | RefusalKind::NotFound) {
                    Error::UnknownJob
                } else {
                    Error::Home(error)
                }
            })?;
    }
    Ok(())
}

impl<P: JobProgram> JobHost<P> {
    /// The authenticated requester may withdraw its own job while it
    /// can still enter and read the origin. Unknown and foreign jobs agree.
    pub fn cancel(&self, caller: EntityId, job: JobId) -> Result<JobStatus, Error> {
        let key = job.key()?;
        self.0.settle_in(job, |d, run, now| {
            require_requester(run, d, caller)?;
            if !run.is_ended() {
                let id = if run.effect() == 0 {
                    d.record_effect_id::<JobRun>(&key, run.ordinal())?
                } else {
                    run.effect()
                };
                match d.origin_effect(id, run.origin())? {
                    EffectStanding::Parked => return Err(Error::JobEnded),
                    EffectStanding::Withdrawn => {
                        run.refuse();
                        return Err(Error::JobEnded);
                    }
                    EffectStanding::Live | EffectStanding::Settled => {}
                }
            }
            run.cancel(now)?;
            run.status()
        })
    }

    /// Replace the signed deadline, preserving the claim generation.
    /// Keep the returned lease for all subsequent calls. A lost reply
    /// cannot revive the previous deadline. Progress is monotone per attempt.
    pub fn heartbeat(
        &self,
        token: &JobLeaseToken,
        progress: Option<JobProgress>,
    ) -> Result<Heartbeat, Error> {
        self.worker_change(token, |run, now| {
            if run.cancelling() {
                return Ok(Heartbeat::Cancelling);
            }
            let expires_at = run.renew(now, progress)?;
            let lease = LeaseTerms {
                home: token.home(),
                epoch: token.recovery_epoch(),
                origin: token.origin(),
                effect: token.effect(),
                generation: token.attempt(),
                job: token.job(),
                agent: token.agent(),
                purpose: token.purpose(),
                kind: token.kind(),
                family: token.family_limits(),
                expires_at,
            }
            .sign(&self.0.signer)?;
            Ok(Heartbeat::Renewed(lease))
        })
    }

    /// Stop a cancelling attempt before its lease expires.
    pub fn acknowledge_cancel(&self, token: &JobLeaseToken) -> Result<(), Error> {
        self.worker_change(token, |run, _| run.acknowledge())
    }

    pub(crate) fn worker_change<R>(
        &self,
        token: &JobLeaseToken,
        mut change: impl FnMut(&mut JobRun, Timestamp) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let attempt = self.0.attempt(token)?;
        let changed = self.0.settle_in(token.job(), |d, run, now| {
            d.require(worth_query_host::Precondition::Before(token.expires_at()))?;
            run.require_attempt(&attempt)?;
            let authority = run.authority()?;
            if run.origin() != token.origin()
                || run.kind() != token.kind()
                || run.effect() != token.effect()
                || authority.agent() != token.agent()
            {
                return Err(Error::LeaseRefused);
            }
            let (question, row) = run.asked(token.effect(), false)?;
            d.require_effect_question(question, row)?;
            token.require_generation(d.require_current_effect(
                token.effect(),
                run.origin(),
                token.agent(),
                token.purpose(),
            )?)?;
            if let JobAuthority::Delegated { grant, target, .. } = authority {
                d.require(worth_query_host::Precondition::GrantStands {
                    subject: token.agent(),
                    target,
                    grant,
                    purpose: Some(token.purpose()),
                })?;
            }
            change(run, now)
        });
        changed.map_err(Error::worker_refusal)
    }
}
