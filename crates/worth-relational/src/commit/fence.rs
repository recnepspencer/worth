//! The writer fence. It never re-runs an action: a prepared commit whose branch has not moved
//! publishes its sealed head as is, and one whose branch moved is admitted only if the verified
//! kernel proves every read it made still holds, in which case the same delta is rebased onto
//! the new head. Anything else is refused with a typed conflict and no effect. The fence may be
//! asked twice of one prepared commit — again under the home lane when home rows moved after its
//! first answer — so it reads the prepared commit and never consumes it.

use super::{
    apply::changes_of,
    probes::probes_hold,
    record::{Advance, CommitRecord, RootDelta},
    root::DbRoot,
    seal::Prepared,
};
use crate::{
    derived::rebase_holds,
    git::{BranchRef, Snapshot},
    kernel::{admit_commit, disjoint_deltas, Dependency, Verdict},
    rows::{RangeStamp, ReadCheck, ReadSet, RowKey, RowSpace, StoredCell},
    schema::InvariantSetDigest,
    ConflictReason, Error,
};
use worth_id::{BranchId, CommitId, Derivation, Domain, Stamp};
use worth_value::{encode_column, Timestamp};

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

pub(super) fn validate(reads: &ReadSet, current: &RowSpace, rewound: bool) -> Result<(), Error> {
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
        let rank = Derivation::new(Domain::FenceRank).fixed(encode_column(key)?.as_bytes());
        ranks.push(rank.word());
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
    let Some(record) = delta.commit() else {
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

/// Whether the branch reads of a home-only delta still hold on `now`.
fn branch_reads_hold(
    now: &DbRoot,
    prepared: &Prepared,
    at: Option<Timestamp>,
) -> Result<(), Error> {
    let seen = &prepared.seen;
    let current = now
        .branches
        .get(&prepared.branch)
        .ok_or(Error::Conflict(ConflictReason::BranchGone))?;
    let head = now.graph.get(current.head)?;
    if current.movement_generation != seen.movement_generation {
        validate(
            &prepared.reads,
            &head.snapshot.rows,
            current.rewinds != seen.rewinds,
        )?;
    }
    probes_hold(
        &prepared.probes.1,
        &prepared.probes.0,
        &head.snapshot.indexes,
        &head.snapshot.rows,
        &now.home_rows,
        at,
    )
}

/// The delta to publish on `now`, with the sealed head when it is still valid (`None`: the apply
/// rebuilds the head from the delta). A commit that writes nothing is judged exactly as one that
/// writes: its answer rests on every home and branch row it read, so it holds only while they
/// do.
pub(crate) fn admit_prepared(
    now: &DbRoot,
    prepared: &Prepared,
    at: Option<Timestamp>,
) -> Result<Option<(RootDelta, Option<Snapshot>)>, Error> {
    validate(&prepared.home_reads, &now.home_rows, false)?;
    prepared.catalog.hold(&now.branches)?;
    prepared.grant_reads.hold(now)?;
    // A home-only delta (records, effects) still rests on every branch row its action read: an
    // effect enqueued for a row since rewritten, undone or deleted must not publish.
    if let Some((gesture, adopted)) = prepared.adopts {
        let open = now
            .branches
            .get(&prepared.branch)
            .and_then(|parent| parent.gesture);
        let head = now.branches.get(&gesture).map(|reference| reference.head);
        if open != Some(gesture) || head != Some(adopted) {
            return Err(Error::HeadMoved {
                branch: gesture,
                heads: None,
            });
        }
    }
    // An observation-dependent answer can disclose a decision even
    // when the action produced no writes.
    let Some((delta, record)) = prepared
        .delta
        .as_ref()
        .and_then(|d| d.commit().map(|r| (d, r)))
    else {
        let observed = !prepared.observations.is_empty();
        if observed || !prepared.reads.is_empty() || !prepared.probes.0.is_empty() {
            branch_reads_hold(now, prepared, at)?;
        }
        return Ok(prepared.delta.clone().map(|delta| (delta, None)));
    };
    let delta = delta.clone();
    let current = now
        .branches
        .get(&prepared.branch)
        .ok_or(Error::Conflict(ConflictReason::BranchGone))?;
    if current.movement_generation == prepared.seen.movement_generation {
        // A grant can reveal a previously hidden hit without a branch advance.
        if at.is_some() {
            branch_reads_hold(now, prepared, at)?;
        }
        return Ok(Some((delta, prepared.snapshot.clone())));
    }
    // A merge was planned against one target head; it never rebases.
    if record.advance == Advance::Merge {
        return Err(Error::HeadMoved {
            branch: prepared.branch,
            heads: None,
        });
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
        Ok(()) => {
            if current.clock != prepared.seen.clock {
                let writes = record.writes.iter().map(|w| (&w.key, w.after.as_ref()));
                check_retirement_clock(record.branch, writes, prepared.seen.clock + 1)?;
            }
            probes_hold(
                &prepared.probes.1,
                &prepared.probes.0,
                &head.snapshot.indexes,
                &head.snapshot.rows,
                &now.home_rows,
                at,
            )?;
            derived_holds(now, prepared, record, current, &head.snapshot)?;
            let target = prepared.probes.1.invariant_digest();
            let reconciled = restamped(record.reconciled, (&prepared.seen, current), target)?;
            let mut delta = delta;
            if let RootDelta::Transaction { ops, .. } = &mut delta
                && let Some(super::RefOp::PublishCommit(rebased)) = ops.first_mut()
            {
                rebased.reconciled = reconciled;
                rebased
                    .derived
                    .rebase(prepared.seen.clock + 1, current.clock + 1);
            }
            Ok(Some((delta, None)))
        }
    }
}

/// A retirement embeds the predicted clock in the persisted record. A producer may already have
/// observed it. Retry the whole transaction when the prediction no longer holds.
pub(super) fn check_retirement_clock<'a>(
    branch: BranchId,
    writes: impl IntoIterator<Item = (&'a RowKey, Option<&'a StoredCell>)>,
    predicted: u64,
) -> Result<(), Error> {
    for (key, after) in writes {
        if crate::naming::is_lineage_row(key)
            && let Some(cell) = after
            && crate::naming::Record::decode(cell)?.retired == predicted
        {
            return Err(Error::HeadMoved {
                branch,
                heads: None,
            });
        }
    }
    Ok(())
}

/// The rule set a commit sealed with `stamp` on `seen` carries once rebased onto `current`. A
/// commit lands reconciled on a reconciled head; one that reconciled the branch itself (every
/// row it read still holds) stays reconciled; one that only inherited the stamp of a head since
/// rewound past its reconciliation is refused, as what it relied on changed; a pending write
/// under another rule set clears inherited reconciliation evidence.
fn restamped(
    stamp: InvariantSetDigest,
    (seen, current): (&BranchRef, &BranchRef),
    target: InvariantSetDigest,
) -> Result<InvariantSetDigest, Error> {
    let reconciling = stamp == target && !seen.reconciled.covers(target);
    match (current.reconciled.covers(target), stamp == target) {
        (true, _) => Ok(target),
        (false, true) if reconciling => Ok(target),
        (false, true) => Err(Error::Conflict(ConflictReason::ReadSetChanged)),
        (false, false) => Ok(InvariantSetDigest::UNRECONCILED),
    }
}

/// Refuses a commit rebased onto a moved head when the head's derived graph would leave a target
/// to settle that the commit did not settle itself, or when no state of the head was kept to
/// tell. A producer's index read holds only if it answers the same over both applied states.
fn derived_holds(
    now: &DbRoot,
    prepared: &Prepared,
    record: &CommitRecord,
    current: &BranchRef,
    head: &Snapshot,
) -> Result<(), Error> {
    let (probes, schema) = &prepared.probes;
    let rows = &head.rows;
    if schema.derived().is_empty() {
        return Ok(());
    }
    let changes = changes_of(rows, &record.writes)?;
    let mut regions = super::probes::producer_regions(probes).peekable();
    if regions.peek().is_none()
        && now
            .derived
            .unaffected(schema, record.branch, current.head, &changes)?
    {
        return Ok(());
    }
    let clock = now.next_clock(current, record.merge_source())?;
    let mut after = rows.clone();
    after.apply_phased(&changes, clock)?;
    if regions.peek().is_some() {
        // A local rank change can expose a move hidden on both opening heads.
        let sealed = prepared
            .snapshot
            .as_ref()
            .ok_or(Error::Corrupt("missing sealed snapshot"))?;
        let indexes =
            super::feed::feed_indexes(schema, head.indexes.clone(), (rows, &after), &changes)?;
        for region in regions {
            if region.observe(schema, &sealed.indexes, &sealed.rows)?
                != region.observe(schema, &indexes, &after)?
            {
                return Err(Error::Conflict(ConflictReason::ReadSetChanged));
            }
        }
    }
    let holds = match now.derived.get(&record.branch).map_or(Ok(None), |slot| {
        slot.for_changes(
            schema,
            record.branch,
            current.head,
            (rows, &after),
            &changes,
            &[],
        )
        .map(Some)
    })? {
        Some(state) => rebase_holds(state, schema, rows, (&changes, clock), &prepared.settled)?,
        None => false,
    };
    if holds {
        Ok(())
    } else {
        Err(Error::Conflict(ConflictReason::ReadSetChanged))
    }
}
