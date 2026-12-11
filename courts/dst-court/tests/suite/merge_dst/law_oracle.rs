//! An independent statement of the last-writer-wins, prefer-richer and
//! additive-set laws over the parts of a field they read, written from
//! their contracts rather than the kernels' code.

use dst_court::Rng;
use worth_merge::{
    FieldOutcome, FieldPresence, FieldSides, LwwWrite, MergePolicy, SetEntry, Versions,
};

use super::field_oracle::{resolve, Resolved};

/// The value a merge under `policy` resolves to, read from the part of the
/// field the policy reads.
pub fn resolved(policy: MergePolicy, sides: &FieldSides, outcome: &FieldOutcome) -> Resolved {
    let pick = |target: Resolved, source: Resolved| match outcome {
        FieldOutcome::Target => target,
        FieldOutcome::Source => source,
        other => resolve(sides, other),
    };
    match policy {
        MergePolicy::LastWriterWins => {
            pick(written(&sides.writes.target), written(&sides.writes.source))
        }
        MergePolicy::PreferRicher => pick(
            Resolved::Presence(sides.presence.target.clone()),
            Resolved::Presence(sides.presence.source.clone()),
        ),
        _ => resolve(sides, outcome),
    }
}

fn written(write: &LwwWrite) -> Resolved {
    Resolved::Write(write.stamp, write.rank, write.value.clone())
}

/// The later `(stamp, rank, value)` write; a side that kept the base's
/// write yields to the other.
pub fn last_writer(writes: &Versions<LwwWrite>) -> Resolved {
    let key = |w: &LwwWrite| (w.stamp, w.rank, w.value.clone());
    let (b, t, s) = (key(&writes.base), key(&writes.target), key(&writes.source));
    let winner = if t == b || (s != b && s > t) {
        &writes.source
    } else {
        &writes.target
    };
    written(winner)
}

/// A value beats a clear beats absence; a one-sided change stands and only
/// two different values conflict.
pub fn richer(presence: &Versions<FieldPresence>) -> Resolved {
    let rank = |p: &FieldPresence| match p {
        FieldPresence::Absent => 0,
        FieldPresence::Clear => 1,
        FieldPresence::Present(_) => 2,
    };
    let (b, t, s) = (&presence.base, &presence.target, &presence.source);
    let kept = if t == s || s == b {
        t
    } else if t == b {
        s
    } else if rank(t) == 2 && rank(s) == 2 {
        return Resolved::Refused("both modified");
    } else if rank(t) >= rank(s) {
        t
    } else {
        s
    };
    Resolved::Presence(kept.clone())
}

/// `(T ∩ S) ∪ (T \ B) ∪ (S \ B)`, refused when a side is not strictly
/// ascending.
pub fn additive(entries: &Versions<Vec<SetEntry>>) -> Resolved {
    let pairs = |side: &[SetEntry]| side.iter().map(|e| (e.member, e.tag)).collect::<Vec<_>>();
    let (b, t, s) = (
        pairs(&entries.base),
        pairs(&entries.target),
        pairs(&entries.source),
    );
    if [&b, &t, &s]
        .iter()
        .any(|side| side.windows(2).any(|w| w[0] >= w[1]))
    {
        return Resolved::Refused("history unavailable");
    }
    let mut merged: Vec<(u64, u64)> = t.iter().chain(&s).copied().collect();
    merged.retain(|e| (t.contains(e) && s.contains(e)) || !b.contains(e));
    merged.sort_unstable();
    merged.dedup();
    Resolved::Entries(merged)
}

/// Each side's write: mostly the base's, else a small stamp and value, so
/// ties on stamp and rank are common.
pub fn writes(rng: &mut Rng) -> Versions<LwwWrite> {
    let draw = |rng: &mut Rng| LwwWrite {
        stamp: rng.below(3),
        rank: rng.below(2),
        value: vec![rng.below(3) as u8],
    };
    let base = draw(rng);
    let side = |rng: &mut Rng| match rng.chance(1, 3) {
        true => base.clone(),
        false => draw(rng),
    };
    Versions {
        target: side(rng),
        source: side(rng),
        base,
    }
}

pub fn presence(rng: &mut Rng) -> Versions<FieldPresence> {
    let draw = |rng: &mut Rng| match rng.index(4) {
        0 => FieldPresence::Absent,
        1 => FieldPresence::Clear,
        n => FieldPresence::Present(vec![n as u8]),
    };
    let base = draw(rng);
    let side = |rng: &mut Rng| match rng.chance(1, 3) {
        true => base.clone(),
        false => draw(rng),
    };
    Versions {
        target: side(rng),
        source: side(rng),
        base,
    }
}

/// Each side's adds over a small `(member, tag)` space, ascending but for
/// an occasional unordered side.
pub fn entries(rng: &mut Rng) -> Versions<Vec<SetEntry>> {
    let draw = |rng: &mut Rng| {
        let mut side: Vec<SetEntry> = (0..rng.below(4))
            .map(|_| SetEntry {
                member: rng.below(3),
                tag: rng.below(2),
            })
            .collect();
        side.sort_by_key(|e| (e.member, e.tag));
        side.dedup();
        if rng.chance(1, 10) {
            side.reverse();
        }
        side
    };
    Versions {
        base: draw(rng),
        target: draw(rng),
        source: draw(rng),
    }
}
