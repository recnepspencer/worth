//! Carriage of a source head's parent closure relative to retained frontiers.
//! Store authenticates each frontier and owns the meaning of each commit body.

use std::collections::BTreeMap;
use worth_foundational::facade::ContentRefId;

use crate::{
    binary_input::BinaryInput,
    binary_output::BinaryOutput,
    denial::{
        WorthQueryPackageArchiveDenial as Denial, WorthQueryPackageArchiveDenialKind as Kind,
    },
    limits::WorthQueryPackageArchiveLimits as Limits,
};

const MAGIC: &[u8; 8] = b"WQADLT01";
const ORIGIN_BYTES: u64 = 32 + 8;
const FRONTIER_BYTES: u64 = ORIGIN_BYTES + 32;
const COMMIT_PREFIX_BYTES: u64 = ORIGIN_BYTES * 2 + 1 + 4;
const CONTENT_PREFIX_BYTES: u64 = 32 + 4;

/// The authored identity carried between separate World runtimes.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct WorthQueryArchiveCommitOrigin {
    pub home_domain: [u8; 32],
    pub commit: u64,
}

/// A required, previously retained parent and its Store fingerprint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryArchiveFrontier {
    pub origin: WorthQueryArchiveCommitOrigin,
    pub fingerprint: [u8; 32],
}

/// A source commit in the archived closure, with ordered parent edges, and the
/// authored bodies it spans, oldest first. A branch's creation has none.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryArchiveCommit<'a> {
    pub origin: WorthQueryArchiveCommitOrigin,
    pub mainline: WorthQueryArchiveCommitOrigin,
    pub merged_source: Option<WorthQueryArchiveCommitOrigin>,
    pub authored_bodies: Vec<&'a [u8]>,
}

/// Native-framed content carried with an authored closure. Its identity is
/// checked by Native's record admission before the value can serve.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryArchiveContent<'a> {
    pub identity: ContentRefId,
    pub frame: &'a [u8],
}

/// External parents in origin order and their complete source closure in
/// topological order. The last commit is the source head.
#[derive(Debug, Eq, PartialEq)]
pub struct WorthQueryArchiveBranchDelta<'a> {
    /// The head the review merges into. The receiver retains it too.
    pub target: WorthQueryArchiveFrontier,
    pub frontiers: Vec<WorthQueryArchiveFrontier>,
    pub commits: Vec<WorthQueryArchiveCommit<'a>>,
    pub content: Vec<WorthQueryArchiveContent<'a>>,
}

pub fn encode_review_branch_delta(
    delta: &WorthQueryArchiveBranchDelta<'_>,
    limits: Limits,
) -> Result<Vec<u8>, Denial> {
    let size = review_branch_delta_encoded_len(delta, limits)?;
    check_parent_closure(delta)?;
    check_content_order(&delta.content)?;
    let mut out = BinaryOutput::with_capacity(size);
    out.raw_bytes(MAGIC);
    out.u32(delta.frontiers.len() as u32);
    out.u32(delta.commits.len() as u32);
    out.u32(delta.content.len() as u32);
    for frontier in std::iter::once(&delta.target).chain(&delta.frontiers) {
        write_origin(&mut out, frontier.origin);
        out.raw_bytes(&frontier.fingerprint);
    }
    for commit in &delta.commits {
        write_origin(&mut out, commit.origin);
        write_origin(&mut out, commit.mainline);
        out.raw_bytes(&[u8::from(commit.merged_source.is_some())]);
        if let Some(merged_source) = commit.merged_source {
            write_origin(&mut out, merged_source);
        }
        out.u32(commit.authored_bodies.len() as u32);
        for body in &commit.authored_bodies {
            out.u32(body.len() as u32);
            out.raw_bytes(body);
        }
    }
    for content in &delta.content {
        out.raw_bytes(&content.identity.0);
        out.u32(content.frame.len() as u32);
        out.raw_bytes(content.frame);
    }
    Ok(out.into_bytes())
}

/// Exact transport backing required by the encoder.
pub fn review_branch_delta_encoded_len(
    delta: &WorthQueryArchiveBranchDelta<'_>,
    limits: Limits,
) -> Result<usize, Denial> {
    check_counts(
        delta.frontiers.len(),
        delta.commits.len(),
        delta.content.len(),
        limits,
    )?;
    let size = delta
        .commits
        .iter()
        .try_fold(
            MAGIC.len() as u64 + 12 + (1 + delta.frontiers.len() as u64) * FRONTIER_BYTES,
            |size, commit| {
                let prefix = COMMIT_PREFIX_BYTES
                    + (u64::from(commit.merged_source.is_some()) * ORIGIN_BYTES);
                commit
                    .authored_bodies
                    .iter()
                    .try_fold(size.checked_add(prefix)?, |size, body| {
                        let length = u32::try_from(body.len()).ok()?;
                        size.checked_add(4 + u64::from(length))
                    })
            },
        )
        .ok_or_else(|| Denial::new(Kind::LogicalByteBudgetExceeded))?;
    let size = delta
        .content
        .iter()
        .try_fold(size, |size, content| {
            let length = u32::try_from(content.frame.len()).ok()?;
            size.checked_add(CONTENT_PREFIX_BYTES + u64::from(length))
        })
        .ok_or_else(|| Denial::new(Kind::LogicalByteBudgetExceeded))?;
    check_bytes(size, limits)?;
    usize::try_from(size).map_err(|_| Denial::new(Kind::LogicalByteBudgetExceeded))
}

pub fn decode_review_branch_delta(
    bytes: &[u8],
    limits: Limits,
) -> Result<WorthQueryArchiveBranchDelta<'_>, Denial> {
    check_bytes(bytes.len() as u64, limits)?;
    let mut input = BinaryInput::new(bytes);
    if input.take(MAGIC.len())? != MAGIC {
        return Err(Denial::new(Kind::InvalidMagic));
    }
    let frontiers = input.u32()? as usize;
    let commits = input.u32()? as usize;
    let content = input.u32()? as usize;
    check_counts(frontiers, commits, content, limits)?;
    let minimum_length = (1 + frontiers as u64) * FRONTIER_BYTES
        + commits as u64 * COMMIT_PREFIX_BYTES
        + content as u64 * CONTENT_PREFIX_BYTES;
    if minimum_length > input.remaining_len() as u64 {
        return Err(Denial::new(Kind::Truncated));
    }
    let delta = WorthQueryArchiveBranchDelta {
        target: read_frontier(&mut input)?,
        frontiers: (0..frontiers)
            .map(|_| read_frontier(&mut input))
            .collect::<Result<_, Denial>>()?,
        commits: (0..commits)
            .map(|_| read_commit(&mut input))
            .collect::<Result<_, _>>()?,
        content: (0..content)
            .map(|_| {
                let identity = ContentRefId(input.array()?);
                let length = input.u32()? as usize;
                Ok(WorthQueryArchiveContent {
                    identity,
                    frame: input.take(length)?,
                })
            })
            .collect::<Result<_, Denial>>()?,
    };
    if !input.is_finished() {
        return Err(Denial::new(Kind::TrailingBytes));
    }
    check_parent_closure(&delta)?;
    check_content_order(&delta.content)?;
    Ok(delta)
}

fn check_counts(
    frontiers: usize,
    commits: usize,
    content: usize,
    limits: Limits,
) -> Result<(), Denial> {
    if frontiers == 0 || commits == 0 {
        return Err(Denial::new(Kind::ReviewArchiveDisconnectedDelta));
    }
    if frontiers.saturating_add(commits).saturating_add(content)
        > limits.narrowed().maximum_records() as usize
    {
        return Err(Denial::new(Kind::RecordBudgetExceeded));
    }
    Ok(())
}

fn check_content_order(content: &[WorthQueryArchiveContent<'_>]) -> Result<(), Denial> {
    if content
        .windows(2)
        .any(|pair| pair[0].identity >= pair[1].identity)
    {
        return Err(Denial::new(Kind::NonCanonicalRecordSequence));
    }
    Ok(())
}

fn check_bytes(size: u64, limits: Limits) -> Result<(), Denial> {
    if size > limits.narrowed().maximum_logical_bytes() {
        return Err(Denial::new(Kind::LogicalByteBudgetExceeded));
    }
    Ok(())
}

fn check_parent_closure(delta: &WorthQueryArchiveBranchDelta<'_>) -> Result<(), Denial> {
    if delta
        .frontiers
        .windows(2)
        .any(|pair| pair[0].origin >= pair[1].origin)
    {
        return Err(Denial::new(Kind::NonCanonicalRecordSequence));
    }
    let mut parents = delta
        .frontiers
        .iter()
        .map(|frontier| (frontier.origin, (false, 0_u32)))
        .collect::<BTreeMap<_, _>>();
    let mut last = None;
    for commit in &delta.commits {
        if commit.merged_source == Some(commit.mainline) {
            return Err(Denial::new(Kind::InvalidRecordShape));
        }
        if parents.contains_key(&commit.origin) {
            return Err(Denial::new(Kind::ReviewArchiveDuplicateCommit));
        }
        let mut depth = 0;
        for origin in [Some(commit.mainline), commit.merged_source]
            .into_iter()
            .flatten()
        {
            let (used, parent_depth) = parents
                .get_mut(&origin)
                .ok_or_else(|| Denial::new(Kind::ReviewArchiveUnknownParent))?;
            *used = true;
            depth = depth.max(*parent_depth + 1);
        }
        let order = (depth, commit.origin);
        if last.is_some_and(|last| order <= last) {
            return Err(Denial::new(Kind::NonCanonicalRecordSequence));
        }
        last = Some(order);
        parents.insert(commit.origin, (false, depth));
    }
    // All nodes but the head must have a child. Parents only precede children,
    // so this also excludes detached components and unused frontiers.
    if parents.into_values().filter(|(used, _)| !used).count() != 1 {
        return Err(Denial::new(Kind::ReviewArchiveDisconnectedDelta));
    }
    Ok(())
}

fn write_origin(out: &mut BinaryOutput, origin: WorthQueryArchiveCommitOrigin) {
    out.raw_bytes(&origin.home_domain);
    out.u64(origin.commit);
}

fn read_origin(input: &mut BinaryInput<'_>) -> Result<WorthQueryArchiveCommitOrigin, Denial> {
    Ok(WorthQueryArchiveCommitOrigin {
        home_domain: input.array()?,
        commit: input.u64()?,
    })
}

fn read_frontier(input: &mut BinaryInput<'_>) -> Result<WorthQueryArchiveFrontier, Denial> {
    Ok(WorthQueryArchiveFrontier {
        origin: read_origin(input)?,
        fingerprint: input.array()?,
    })
}

fn read_commit<'a>(input: &mut BinaryInput<'a>) -> Result<WorthQueryArchiveCommit<'a>, Denial> {
    let origin = read_origin(input)?;
    let mainline = read_origin(input)?;
    let merged_source = match input.u8()? {
        0 => None,
        1 => Some(read_origin(input)?),
        _ => return Err(Denial::new(Kind::InvalidBooleanEncoding)),
    };
    let bodies = input.u32()? as usize;
    if bodies.saturating_mul(4) > input.remaining_len() {
        return Err(Denial::new(Kind::Truncated));
    }
    let authored_bodies = (0..bodies)
        .map(|_| {
            let length = input.u32()? as usize;
            input.take(length)
        })
        .collect::<Result<_, _>>()?;
    Ok(WorthQueryArchiveCommit {
        origin,
        mainline,
        merged_source,
        authored_bodies,
    })
}
