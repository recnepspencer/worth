//! How intakes are named, and whether the record of a job or delivery
//! names one: a job's intake is named for its attempt and result, a
//! delivery's for its inbox key, so a retry finds the same intake and no
//! other attempt, result or delivery ever does.
use worth_query_decl::{Declares, Record, WorthProgram};
use worth_query_host::{BranchId, GovernanceTx, Home};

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
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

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

/// Whether intake `name` of `policy`, branch `branch`, is the one its
/// job's record names: its id begins with the job's.
pub(crate) fn job<P: WorthProgram + Declares<Record, JobRun>>(
    g: &mut GovernanceTx<'_, P>,
    policy: StagingPolicy,
    name: &str,
    branch: BranchId,
) -> Result<Option<BranchId>, Error> {
    let job = policy
        .intake_id(name)
        .and_then(|id| id.get(..64))
        .and_then(unhex);
    let Some(job) = job else {
        return Ok(None);
    };
    let run = g.record::<JobRun>(&JobId::from_bytes(job).key()?)?;
    Ok(run
        .filter(|run| run.waiting_intake() == Some(branch))
        .map(|run| run.origin()))
}

/// Records the terminal intake disposition on the job record naming `branch`.
pub(crate) fn settle_job<P: WorthProgram + Declares<Record, JobRun>>(
    home: &Home<P>,
    policy: StagingPolicy,
    name: &str,
    branch: BranchId,
    disposition: IntakeDisposition,
) -> Result<(), Error> {
    let Some(job) = policy
        .intake_id(name)
        .and_then(|id| id.get(..64))
        .and_then(unhex)
    else {
        return Ok(());
    };
    let key = JobId::from_bytes(job).key()?;
    home.govern(|g| {
        if let Some(mut run) = g.record::<JobRun>(&key)?
            && run.waiting_intake() == Some(branch)
        {
            run.settle_intake(disposition)?;
            g.put_record(run)?;
        }
        Ok(())
    })
}

/// Webhook inbox entries record quarantine state directly and need no job disposition update.
pub(crate) fn settle_delivery<P: WorthProgram>(
    _: &Home<P>,
    _: StagingPolicy,
    _: &str,
    _: BranchId,
    _: IntakeDisposition,
) -> Result<(), Error> {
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
    let Some(key) = policy.intake_id(name).and_then(unhex) else {
        return Ok(None);
    };
    let entry = g.record::<WebhookInbox>(&InboxKey::from_bytes(key).key()?)?;
    Ok((entry.and_then(|entry| entry.intake()) == Some(branch)).then_some(worth_query_host::MAIN))
}
