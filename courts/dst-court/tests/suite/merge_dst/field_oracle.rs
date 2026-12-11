//! An independent statement of every field policy's documented result,
//! written from the policy contracts rather than the reconciler's code,
//! plus the side exchange the symmetry law is stated over.

use std::collections::BTreeMap;

use worth_merge::{
    reconcile_field, ComparatorVerdict, ConcurrentRule, CounterEvent, CustomPolicyLaws,
    FieldOutcome, FieldPresence, FieldSides, MergePolicy, SignedDelta, TagPresence, Versions,
};

use super::law_oracle::{additive, last_writer, resolved, richer};

/// The value a merge resolves to, with `Target`/`Source` replaced by the
/// side's image so outcomes compare across a side exchange.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved {
    Image(Option<Vec<u8>>),
    Count(i128),
    Members(Vec<u64>),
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
        FieldOutcome::Count(count) => Resolved::Count(count.to_i128().expect("in range")),
        FieldOutcome::Members(members) => Resolved::Members(members.clone()),
        FieldOutcome::Entries(entries) => {
            Resolved::Entries(entries.iter().map(|e| (e.member, e.tag)).collect())
        }
        FieldOutcome::BothModified => Resolved::Refused("both modified"),
        FieldOutcome::ConcurrentAddRemove => Resolved::Refused("concurrent add/remove"),
        FieldOutcome::SetRemovalForbidden => Resolved::Refused("set removal forbidden"),
        FieldOutcome::CounterOutOfRange => Resolved::Refused("counter out of range"),
        FieldOutcome::HistoryUnavailable => Resolved::Refused("history unavailable"),
        FieldOutcome::AsymmetricComparator => Resolved::Refused("asymmetric comparator"),
    }
}

/// The same field seen from the other side of the merge.
pub fn exchanged(sides: &FieldSides) -> FieldSides {
    FieldSides {
        target: sides.source.clone(),
        source: sides.target.clone(),
        target_events: sides.source_events.clone(),
        source_events: sides.target_events.clone(),
        tags: sides
            .tags
            .iter()
            .map(|t| TagPresence {
                tag: t.tag,
                base: t.base,
                target: t.source,
                source: t.target,
            })
            .collect(),
        verdict: sides.exchanged_verdict,
        exchanged_verdict: sides.verdict,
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

fn verdict(sides: &FieldSides, verdict: ComparatorVerdict) -> Resolved {
    match verdict {
        ComparatorVerdict::Target => Resolved::Image(sides.target.clone()),
        ComparatorVerdict::Source => Resolved::Image(sides.source.clone()),
        ComparatorVerdict::Conflict => Resolved::Refused("both modified"),
    }
}

fn mirror(verdict: ComparatorVerdict) -> ComparatorVerdict {
    match verdict {
        ComparatorVerdict::Target => ComparatorVerdict::Source,
        ComparatorVerdict::Source => ComparatorVerdict::Target,
        ComparatorVerdict::Conflict => ComparatorVerdict::Conflict,
    }
}

/// Each event id counted once across both sides; malformed lists are
/// unavailable history.
fn counter(sides: &FieldSides) -> Resolved {
    let ascending = |events: &[CounterEvent]| events.windows(2).all(|w| w[0].event < w[1].event);
    if !ascending(&sides.target_events) || !ascending(&sides.source_events) {
        return Resolved::Refused("history unavailable");
    }
    let mut union: BTreeMap<u64, i128> = BTreeMap::new();
    for event in sides.target_events.iter().chain(&sides.source_events) {
        let weight = event.weight.to_i128().expect("small weights");
        if *union.entry(event.event).or_insert(weight) != weight {
            return Resolved::Refused("history unavailable");
        }
    }
    let total = sides.base_count.to_i128().expect("small") + union.values().sum::<i128>();
    let (lo, hi) = (
        sides.minimum.to_i128().expect("small"),
        sides.maximum.to_i128().expect("small"),
    );
    if (lo..=hi).contains(&total) {
        Resolved::Count(total)
    } else {
        Resolved::Refused("counter out of range")
    }
}

fn union_only(tags: &[TagPresence]) -> Resolved {
    if tags.iter().any(|t| t.base && (!t.target || !t.source)) {
        return Resolved::Refused("set removal forbidden");
    }
    Resolved::Members(
        tags.iter()
            .filter(|t| t.target || t.source)
            .map(|t| t.tag)
            .collect(),
    )
}

/// Observed-remove semantics over a member's entries.
pub fn tombstoned(tags: &[TagPresence], rule: ConcurrentRule) -> Resolved {
    let kept =
        |t: &&TagPresence| (t.target && t.source) || (t.target && !t.base) || (t.source && !t.base);
    let target_added = |t: &TagPresence| t.target && !t.base && !t.source;
    let source_added = |t: &TagPresence| t.source && !t.base && !t.target;
    let target_race = tags.iter().any(target_added) && tags.iter().any(|t| t.base && !t.source);
    let source_race = tags.iter().any(source_added) && tags.iter().any(|t| t.base && !t.target);
    let live = tags.iter().filter(kept);
    match rule {
        ConcurrentRule::Conflict if target_race || source_race => {
            Resolved::Refused("concurrent add/remove")
        }
        ConcurrentRule::Conflict | ConcurrentRule::AddWins => {
            Resolved::Members(live.map(|t| t.tag).collect())
        }
        ConcurrentRule::RemoveWins => Resolved::Members(
            live.filter(|t| !(target_race && target_added(t)) && !(source_race && source_added(t)))
                .map(|t| t.tag)
                .collect(),
        ),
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
        MergePolicy::UnionOnlySet => union_only(&sides.tags),
        MergePolicy::TombstonedSet(rule) => tombstoned(&sides.tags, rule),
        MergePolicy::Custom(CustomPolicyLaws::TargetBiased) => verdict(sides, sides.verdict),
        MergePolicy::Custom(CustomPolicyLaws::Symmetric) => match plain_value(sides) {
            Resolved::Refused(_) if sides.exchanged_verdict != mirror(sides.verdict) => {
                Resolved::Refused("asymmetric comparator")
            }
            Resolved::Refused(_) => verdict(sides, sides.verdict),
            one_sided => one_sided,
        },
    }
}

pub fn delta(value: i64) -> SignedDelta {
    SignedDelta::from_i64(value)
}

/// Merging a value with itself yields it.
pub(super) fn idempotence(sides: &FieldSides) {
    let same = FieldSides {
        source: sides.target.clone(),
        source_events: sides.target_events.clone(),
        tags: sides
            .tags
            .iter()
            .map(|t| TagPresence {
                source: t.target,
                ..*t
            })
            .collect(),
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
    let live: Vec<u64> = same
        .tags
        .iter()
        .filter(|t| t.target)
        .map(|t| t.tag)
        .collect();
    for rule in [
        ConcurrentRule::Conflict,
        ConcurrentRule::AddWins,
        ConcurrentRule::RemoveWins,
    ] {
        let set = reconcile_field(MergePolicy::TombstonedSet(rule), &same);
        assert_eq!(
            resolve(&same, &set),
            Resolved::Members(live.clone()),
            "set merge(b, x, x) == x under {rule:?}"
        );
    }
    let ascending = same
        .target_events
        .windows(2)
        .all(|w| w[0].event < w[1].event);
    let total = same.base_count.to_i128().expect("small")
        + same
            .target_events
            .iter()
            .map(|e| e.weight.to_i128().expect("small"))
            .sum::<i128>();
    if ascending && (-6..=6).contains(&total) {
        let count = reconcile_field(MergePolicy::MonotonicCounter, &same);
        assert_eq!(
            resolve(&same, &count),
            Resolved::Count(total),
            "a counter merged with its own history counts each event once"
        );
    }
}

/// When the target never moved from the base, the merge is the source.
pub(super) fn base_agreement(sides: &FieldSides) {
    let unmoved = FieldSides {
        target: sides.base.clone(),
        target_events: Vec::new(),
        tags: sides
            .tags
            .iter()
            .map(|t| TagPresence {
                target: t.base,
                ..*t
            })
            .collect(),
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
    let live: Vec<u64> = unmoved
        .tags
        .iter()
        .filter(|t| t.source)
        .map(|t| t.tag)
        .collect();
    for rule in [
        ConcurrentRule::Conflict,
        ConcurrentRule::AddWins,
        ConcurrentRule::RemoveWins,
    ] {
        let set = reconcile_field(MergePolicy::TombstonedSet(rule), &unmoved);
        assert_eq!(
            resolve(&unmoved, &set),
            Resolved::Members(live.clone()),
            "set merge(b, b, x) == x under {rule:?}"
        );
    }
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
