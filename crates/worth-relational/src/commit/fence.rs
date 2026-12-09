//! The writer fence. It never re-runs an action: a prepared commit whose
//! branch has not moved publishes its sealed head as is, and one whose
//! branch moved is admitted only if the verified kernel proves every read it
//! made still holds, in which case the same delta is rebased onto the new
//! head. Anything else is refused with a typed conflict and no effect.

use sha2::{Digest, Sha256};
use worth_id::{CommitId, Stamp};
use worth_value::encode_column;

use super::record::RootDelta;
use super::root::DbRoot;
use super::seal::Prepared;
use crate::git::Snapshot;
use crate::kernel::{admit_commit, disjoint_deltas, Dependency, Verdict};
use crate::rows::{RangeStamp, ReadCheck, ReadSet, RowKey, RowSpace};
use crate::{ConflictReason, Error};

fn word(stamp: Option<Stamp>) -> u128 {
    stamp.map_or(0, |stamp| {
        (u128::from(stamp.epoch().get()) << 64 | u128::from(stamp.seq().get())) + 1
    })
}

fn dependency(check: ReadCheck) -> Dependency {
    let range = |stamp: RangeStamp| (stamp.count, word(stamp.newest));
    let (seen, now) = match check {
        ReadCheck::Point { seen, now } => (
            (u64::from(seen.is_some()), word(seen)),
            (u64::from(now.is_some()), word(now)),
        ),
        ReadCheck::Range { seen, now } => (range(seen), range(now)),
    };
    Dependency {
        seen_count: seen.0,
        seen_newest: seen.1,
        now_count: now.0,
        now_newest: now.1,
    }
}

fn validate(reads: &ReadSet, current: &RowSpace, rewound: bool) -> Result<(), Error> {
    let dependencies = reads
        .checks(current)
        .map(|check| check.map(dependency))
        .collect::<Result<Vec<Dependency>, Error>>()?;
    match admit_commit(&dependencies, rewound) {
        Verdict::Admit => Ok(()),
        Verdict::Rewound => Err(Error::Conflict(ConflictReason::Rewound)),
        Verdict::Changed { .. } => Err(Error::Conflict(ConflictReason::ReadSetChanged)),
    }
}

/// The strictly ascending ranks of `keys`.
fn ranks<'a>(keys: impl Iterator<Item = &'a RowKey>) -> Result<Vec<u64>, Error> {
    let mut ranks = Vec::new();
    for key in keys {
        let digest = Sha256::digest(encode_column(key)?.as_bytes());
        ranks.push(u64::from_le_bytes(
            digest[..8]
                .try_into()
                .map_err(|_| Error::Corrupt("digest"))?,
        ));
    }
    ranks.sort_unstable();
    ranks.dedup();
    Ok(ranks)
}

/// Whether the commits that moved the branch since `seen` wrote a key this
/// delta writes: the conflict is then write-write, not a stale read.
fn overlaps(
    now: &DbRoot,
    delta: &RootDelta,
    seen: CommitId,
    head: CommitId,
) -> Result<bool, Error> {
    let RootDelta::Commit(record) = delta else {
        return Ok(false);
    };
    let ours = ranks(record.writes.iter().map(|write| &write.key))?;
    let mut moved = Vec::new();
    for node in now.graph.exclusive(head, seen)? {
        moved.push(node.writes.load()?);
    }
    let theirs = ranks(
        moved
            .iter()
            .flat_map(|writes| writes.iter().map(|write| &write.key)),
    )?;
    Ok(!disjoint_deltas(&ours, &theirs))
}

/// The delta to publish on `now`, with the sealed head when it is still
/// valid (`None`: the apply rebuilds the head from the delta).
pub(crate) fn admit(
    now: &DbRoot,
    prepared: Prepared,
) -> Result<Option<(RootDelta, Option<Snapshot>)>, Error> {
    let Some(delta) = prepared.delta else {
        return Ok(None);
    };
    validate(&prepared.home_reads, &now.home_rows, false)?;
    let RootDelta::Commit(_) = &delta else {
        return Ok(Some((delta, None)));
    };
    let current = now
        .branches
        .get(&prepared.branch)
        .ok_or(Error::Conflict(ConflictReason::BranchGone))?;
    if current.movement_generation == prepared.seen.movement_generation {
        return Ok(Some((delta, prepared.snapshot)));
    }
    let head = now.graph.get(current.head)?;
    match validate(
        &prepared.reads,
        &head.snapshot.rows,
        current.rewinds != prepared.seen.rewinds,
    ) {
        Err(Error::Conflict(ConflictReason::ReadSetChanged))
            if overlaps(now, &delta, prepared.seen.head, current.head)? =>
        {
            Err(Error::Conflict(ConflictReason::WriteWrite))
        }
        Err(refused) => Err(refused),
        Ok(()) => Ok(Some((delta, None))),
    }
}
