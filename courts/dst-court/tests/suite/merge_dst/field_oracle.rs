//! An independent statement of every field policy's documented result,
//! written from the policy contracts rather than the reconciler's code,
//! plus the side exchange the symmetry law is stated over.

use worth_merge::{
    reconcile_field, FieldOutcome, FieldPresence, FieldSides, MergePolicy, Versions,
};

use super::law_oracle::{additive, last_writer, resolved, richer};

/// The value a merge resolves to, with `Target`/`Source` replaced by the
/// side's image so outcomes compare across a side exchange.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved {
    Image(Option<Vec<u8>>),
    Count(i128),
    /// A last-writer-wins write: stamp, rank and value.
    Write(u64, u64, Vec<u8>),
    Presence(FieldPresence),
    /// An additive set's `(member, tag)` entries.
    Entries(Vec<(u64, u64)>),
    Refused(&'static str),
}

pub fn resolve(sides: &FieldSides, outcome: &FieldOutcome) -> Resolved {
    match outcome {
        FieldOutcome::Target => Resolved::Image(sides.target.clone()),
        FieldOutcome::Source => Resolved::Image(sides.source.clone()),
        FieldOutcome::Count(count) => Resolved::Count(i128::from(*count)),
        FieldOutcome::Entries(entries) => {
            Resolved::Entries(entries.iter().map(|e| (e.member, e.tag)).collect())
        }
        FieldOutcome::BothModified => Resolved::Refused("both modified"),
        FieldOutcome::CounterOutOfRange => Resolved::Refused("counter out of range"),
        FieldOutcome::HistoryUnavailable => Resolved::Refused("history unavailable"),
    }
}

/// The same field seen from the other side of the merge.
pub fn exchanged(sides: &FieldSides) -> FieldSides {
    FieldSides {
        target: sides.source.clone(),
        source: sides.target.clone(),
        counts: swapped(&sides.counts),
        writes: swapped(&sides.writes),
        presence: swapped(&sides.presence),
        entries: swapped(&sides.entries),
        ..sides.clone()
    }
}

fn swapped<T: Clone>(versions: &Versions<T>) -> Versions<T> {
    Versions {
        base: versions.base.clone(),
        target: versions.source.clone(),
        source: versions.target.clone(),
    }
}

/// `versions` with `source` on the source side.
fn sourced<T: Clone>(versions: &Versions<T>, source: &T) -> Versions<T> {
    Versions {
        source: source.clone(),
        ..versions.clone()
    }
}

fn plain_value(sides: &FieldSides) -> Resolved {
    let (b, t, s) = (&sides.base, &sides.target, &sides.source);
    if t == s || s == b {
        Resolved::Image(t.clone())
    } else if t == b {
        Resolved::Image(s.clone())
    } else {
        Resolved::Refused("both modified")
    }
}

/// Apply only the part of the source change absent from the target.
fn counter(sides: &FieldSides) -> Resolved {
    let change = i128::from(sides.counts.source) - i128::from(sides.counts.base);
    let total = i128::from(sides.counts.target) + (change - sides.overlap);
    let (lo, hi) = (i128::from(sides.minimum), i128::from(sides.maximum));
    if (lo..=hi).contains(&total) {
        Resolved::Count(total)
    } else {
        Resolved::Refused("counter out of range")
    }
}

/// What the policy's contract says the merge resolves to.
pub fn expected(policy: MergePolicy, sides: &FieldSides) -> Resolved {
    match policy {
        MergePolicy::FailOnConflict => plain_value(sides),
        MergePolicy::MonotonicCounter => counter(sides),
        MergePolicy::LastWriterWins => last_writer(&sides.writes),
        MergePolicy::PreferRicher => richer(&sides.presence),
        MergePolicy::AdditiveSet => additive(&sides.entries),
    }
}

/// Merging a value with itself yields it.
pub(super) fn idempotence(sides: &FieldSides) {
    let same = FieldSides {
        source: sides.target.clone(),
        counts: sourced(&sides.counts, &sides.counts.target),
        overlap: i128::from(sides.counts.target) - i128::from(sides.counts.base),
        writes: sourced(&sides.writes, &sides.writes.target),
        presence: sourced(&sides.presence, &sides.presence.target),
        entries: sourced(&sides.entries, &sides.entries.target),
        ..sides.clone()
    };
    laws_keep(
        &same,
        &same.writes.target,
        &same.presence.target,
        "merge(b, x, x) == x",
    );
    let plain = reconcile_field(MergePolicy::FailOnConflict, &same);
    assert_eq!(
        resolve(&same, &plain),
        Resolved::Image(same.target.clone()),
        "merge(b, x, x) == x"
    );
    let total = i128::from(same.counts.target);
    if (same.minimum..=same.maximum).contains(&same.counts.target) {
        let count = reconcile_field(MergePolicy::MonotonicCounter, &same);
        assert_eq!(
            resolve(&same, &count),
            Resolved::Count(total),
            "a counter merged with its own history retains its value"
        );
    }
}

/// When the target never moved from the base, the merge is the source.
pub(super) fn base_agreement(sides: &FieldSides) {
    let unmoved = FieldSides {
        target: sides.base.clone(),
        counts: Versions {
            target: sides.counts.base,
            ..sides.counts.clone()
        },
        overlap: 0,
        writes: Versions {
            target: sides.writes.base.clone(),
            ..sides.writes.clone()
        },
        presence: Versions {
            target: sides.presence.base.clone(),
            ..sides.presence.clone()
        },
        entries: Versions {
            target: sides.entries.base.clone(),
            ..sides.entries.clone()
        },
        ..sides.clone()
    };
    laws_keep(
        &unmoved,
        &unmoved.writes.source,
        &unmoved.presence.source,
        "merge(b, b, x) == x",
    );
    let plain = reconcile_field(MergePolicy::FailOnConflict, &unmoved);
    assert_eq!(
        resolve(&unmoved, &plain),
        Resolved::Image(unmoved.source.clone()),
        "merge(b, b, x) == x"
    );
}

/// The last-writer-wins and prefer-richer laws keep `write` and `presence`,
/// and an ascending additive set keeps the source's entries, per `law`.
fn laws_keep(
    sides: &FieldSides,
    write: &worth_merge::LwwWrite,
    presence: &FieldPresence,
    law: &str,
) {
    let lww = reconcile_field(MergePolicy::LastWriterWins, sides);
    let kept = Resolved::Write(write.stamp, write.rank, write.value.clone());
    assert_eq!(
        resolved(MergePolicy::LastWriterWins, sides, &lww),
        kept,
        "LWW {law}"
    );
    let rich = reconcile_field(MergePolicy::PreferRicher, sides);
    assert_eq!(
        resolved(MergePolicy::PreferRicher, sides, &rich),
        Resolved::Presence(presence.clone()),
        "prefer-richer {law}"
    );
    let source: Vec<(u64, u64)> = (sides.entries.source.iter())
        .map(|e| (e.member, e.tag))
        .collect();
    if let Resolved::Entries(merged) = additive(&sides.entries) {
        assert_eq!(merged, source, "additive set {law}");
        let set = reconcile_field(MergePolicy::AdditiveSet, sides);
        assert_eq!(
            resolve(sides, &set),
            Resolved::Entries(source),
            "additive set {law}"
        );
    }
}
