//! How intakes are named, and whether the record of a job or delivery
//! names one: a job's intake is named for its attempt and result, a
//! delivery's for its inbox key, so a retry finds the same intake and no
//! other attempt, result or delivery ever does.
use crate::record::{RunControl, RunState};
use worth_query_decl::lowering::{Declares, Record};
use worth_query_decl::WorthProgram;
use worth_query_host::{BranchId, GovernanceTx, Home, RefTransaction, Session};
use worth_query_ops::{OpsHome, OpsRefTransactionExt};

use crate::inbox::{InboxKey, WebhookInbox};
use crate::record::{IntakeDisposition, JobId, JobRun};
use crate::{Error, StagingPolicy};

const MAX_PREFIX: usize = 48;

impl StagingPolicy {
    /// Refuses a policy with no room for an intake, or whose prefix is
    /// empty, longer than 48 bytes, holds anything but lowercase letters,
    /// digits and `-_./`, or an empty, `.` or `..` path segment.
    pub(crate) fn validate(&self) -> Result<(), Error> {
        staging_valid(self.branch_prefix, self.max_open_branches)
            .then_some(())
            .ok_or(Error::InvalidConfig)
    }

    /// The names of this policy's intakes begin `<prefix>/`.
    pub(crate) fn scope(&self) -> String {
        format!("{}/", self.branch_prefix)
    }

    /// The intake named by `id`, as `<prefix>/<id>`.
    pub(crate) fn intake_name(&self, id: &str) -> String {
        format!("{}{id}", self.scope())
    }

    /// What follows `<prefix>/` in intake `name` of this policy.
    pub(crate) fn intake_id<'a>(&self, name: &'a str) -> Option<&'a str> {
        name.strip_prefix(&self.scope())
    }
}

/// Whether a policy with `prefix` and room for `max_open_branches` intakes
/// is well formed, as [`StagingPolicy::validate`] decides.
pub(crate) fn staging_valid(prefix: &str, max_open_branches: u16) -> bool {
    let safe = |c: char| {
        c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.' | '/')
    };
    max_open_branches > 0
        && (1..=MAX_PREFIX).contains(&prefix.len())
        && prefix.chars().all(safe)
        && prefix.split('/').all(|s| !matches!(s, "" | "." | ".."))
}

/// `bytes` in lowercase hex.
pub(crate) use worth_id::encode_hex as hex;

/// The 32 bytes `text` spells in lowercase hex.
pub(crate) fn unhex(text: &str) -> Option<[u8; 32]> {
    let mut bytes = [0; 32];
    let digits = text.as_bytes();
    if digits.len() != 64 {
        return None;
    }
    for (byte, pair) in bytes.iter_mut().zip(digits.chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(bytes)
}

/// The intake attempt `generation` of `job` lands result `digest` on under
/// `policy`: `<prefix>/<job>-a<generation>-<digest>`, so another attempt or
/// result never finds it.
pub(crate) fn job_intake(
    policy: StagingPolicy,
    job: JobId,
    generation: u64,
    digest: [u8; 32],
) -> String {
    let id = format!(
        "{}-a{generation}-{}",
        hex(&job.to_bytes()),
        hex(&digest[..8])
    );
    policy.intake_name(&id)
}

/// The attempt whose intake id `id` is: `<job>-a<attempt>-<digest>`.
pub(crate) fn job_attempt(id: &str) -> Option<u64> {
    id.get(66..)?.split_once('-')?.0.parse().ok()
}

/// The job whose intake `name` of `policy` is; none when a delivery's.
fn job_of(policy: StagingPolicy, name: &str) -> Option<JobId> {
    let id = policy.intake_id(name)?;
    job_attempt(id)?;
    id.get(..64).and_then(unhex).map(JobId::from_bytes)
}

/// The delivery whose intake `name` of `policy` is; none when a job's.
fn delivery_of(policy: StagingPolicy, name: &str) -> Option<InboxKey> {
    let key = policy.intake_id(name).and_then(unhex)?;
    Some(InboxKey::from_bytes(key))
}

/// Whether intake `name` of `policy`, branch `branch`, is the one its
/// job's record names: its id begins with the job's.
pub(crate) fn job<P: WorthProgram + Declares<Record, JobRun>>(
    g: &mut GovernanceTx<'_, P>,
    policy: StagingPolicy,
    name: &str,
    branch: BranchId,
) -> Result<Option<BranchId>, Error> {
    let Some(job) = job_of(policy, name) else {
        return Ok(None);
    };
    let Some(run) = g.record::<JobRun>(&job.key()?)? else {
        return Ok(None);
    };
    run.validate_state()?;
    Ok((run.waiting_intake() == Some(branch)).then_some(run.origin()))
}

/// Attaches atomic `Landed` disposition settlement onto `publication` for the
/// job record naming `branch`, committing in the same WAL frame as the merge
/// and branch closure.
pub(crate) fn attach_job_land<'s, P: WorthProgram + Declares<Record, JobRun>>(
    home: &Home<P>,
    publication: RefTransaction<'s, P>,
    policy: StagingPolicy,
    name: &str,
    branch: BranchId,
) -> Result<RefTransaction<'s, P>, Error> {
    let key = job_of(policy, name).ok_or(Error::UnknownIntake)?.key()?;
    let (question, row) = home.govern_read(|g| {
        let run = g.record::<JobRun>(&key)?.ok_or(Error::UnknownIntake)?;
        if run.waiting_intake() != Some(branch) {
            return Err(Error::UnknownIntake);
        }
        run.asked(run.effect(), true)
    })?;
    let publication = publication
        .require_effect_question(home, question, row)
        .map_err(|error| Error::from(error).worker_refusal())?;
    Ok(
        publication.with_governance_record::<JobRun>(home, &key, move |cur, merge_commit| {
            if let Some(run) = &cur {
                run.validate_state()?;
            }
            if let Some(mut run) = cur
                && run.waiting_intake() == Some(branch)
            {
                run.settle_intake(IntakeDisposition::Landed {
                    intake_id: branch,
                    merge_commit,
                })?;
                return Ok(Some(run));
            }
            Err(Error::UnknownIntake.into())
        })?,
    )
}

/// Deletes exact intake `branch` on `home` as `reviewer` and records `Rejected`
/// disposition on its job record atomically in the same WAL frame. One its
/// record does not name yet settles nothing, and never will be named.
pub(crate) fn reject_job<P: WorthProgram + Declares<Record, JobRun>>(
    home: &Home<P>,
    reviewer: &Session<P>,
    policy: StagingPolicy,
    name: &str,
    branch: BranchId,
) -> Result<(), Error> {
    let key = job_of(policy, name).ok_or(Error::UnknownIntake)?.key()?;
    // Refuses a corrupt record by its own error; the deletion judges the
    // record again in its own publication.
    home.govern(|g| self::job(g, policy, name, branch))?;
    OpsHome::new(home).delete_branch_with_record::<JobRun>(reviewer, branch, &key, move |cur| {
        if let Some(run) = &cur {
            run.validate_state()?;
        }
        if let Some(mut run) = cur
            && run.waiting_intake() == Some(branch)
        {
            run.settle_intake(IntakeDisposition::Rejected { intake_id: branch })?;
            return Ok(Some(run));
        }
        Ok(None)
    })?;
    Ok(())
}

/// Webhook inbox entries record quarantine state directly and need no job disposition update.
pub(crate) fn attach_delivery_land<'s, P: WorthProgram>(
    _: &Home<P>,
    publication: RefTransaction<'s, P>,
    _: StagingPolicy,
    _: &str,
    _: BranchId,
) -> Result<RefTransaction<'s, P>, Error> {
    Ok(publication)
}

/// Deletes exact webhook intake `branch` on `home` as `reviewer`; a job's
/// intake is refused, since its deletion must settle the job.
pub(crate) fn reject_delivery<P: WorthProgram>(
    home: &Home<P>,
    reviewer: &Session<P>,
    policy: StagingPolicy,
    name: &str,
    branch: BranchId,
) -> Result<(), Error> {
    delivery_of(policy, name).ok_or(Error::UnknownIntake)?;
    OpsHome::new(home).delete_branch_by_id(reviewer, branch)?;
    Ok(())
}

/// Whether intake `name` of `policy`, branch `branch`, is the one its
/// delivery's entry is quarantined on: its id is the delivery's key.
pub(crate) fn delivery<P: WorthProgram + Declares<Record, WebhookInbox>>(
    g: &mut GovernanceTx<'_, P>,
    policy: StagingPolicy,
    name: &str,
    branch: BranchId,
) -> Result<Option<BranchId>, Error> {
    let Some(key) = delivery_of(policy, name) else {
        return Ok(None);
    };
    let entry = g.record::<WebhookInbox>(&key.key()?)?;
    Ok((entry.and_then(|entry| entry.intake()) == Some(branch)).then_some(worth_query_host::MAIN))
}
