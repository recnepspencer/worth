//! `worth-merge` algebra under randomized three-way and criss-cross merge
//! histories: every field policy against an independent statement of its
//! contract, the symmetry, idempotence and base-agreement laws on the real
//! reconciler, per-key map composition, merge-base discovery on random
//! DAGs and plan digests that ignore construction order.

mod field_oracle;
mod history;
mod law_oracle;

use std::collections::BTreeMap;

use dst_court::{Matrix, Rng, Trace};
use worth_id::CommitId;
use worth_merge::{
    check_all_bases_agree, reconcile_field, ComparatorVerdict, ConcurrentRule, CounterEvent,
    CustomPolicyLaws, Error, FieldOutcome, FieldSides, MergePlan, MergePolicy, SetEntry,
    TagPresence,
};

use super::matrix_run::run_matrix;
use field_oracle::{base_agreement, delta, exchanged, expected, idempotence, resolve, Resolved};
use law_oracle::resolved;

pub const MATRIX: Matrix = Matrix::new("merge_dst", 32, 250);

const POLICIES: [MergePolicy; 10] = [
    MergePolicy::FailOnConflict,
    MergePolicy::MonotonicCounter,
    MergePolicy::LastWriterWins,
    MergePolicy::PreferRicher,
    MergePolicy::AdditiveSet,
    MergePolicy::UnionOnlySet,
    MergePolicy::TombstonedSet(ConcurrentRule::Conflict),
    MergePolicy::TombstonedSet(ConcurrentRule::AddWins),
    MergePolicy::TombstonedSet(ConcurrentRule::RemoveWins),
    MergePolicy::Custom(CustomPolicyLaws::Symmetric),
];

#[test]
fn merge_dst() {
    run_matrix(&MATRIX, simulate);
}

fn simulate(seed: u64, steps: usize, trace: &mut Trace) {
    let mut rng = Rng::new(seed);
    for step in 0..steps {
        match rng.weighted(&[10, 2, 4, 3, 2]) {
            0 => field_laws(&mut rng, step, trace),
            1 => bases_agree(&mut rng, step, trace),
            2 => map_merge(&mut rng, step, trace),
            3 => history::walk(&mut rng, step, trace),
            _ => plan_digest(&mut rng, step, trace),
        }
    }
}

pub fn image(rng: &mut Rng) -> Option<Vec<u8>> {
    match rng.index(4) {
        0 => None,
        n => Some(vec![n as u8]),
    }
}

fn verdict(rng: &mut Rng) -> ComparatorVerdict {
    *rng.pick(&[
        ComparatorVerdict::Target,
        ComparatorVerdict::Source,
        ComparatorVerdict::Conflict,
    ])
    .expect("a pick from a non-empty pool")
}

/// Mostly ascending event lists drawn from a shared id space, so the two
/// sides often observed the same event; occasionally malformed.
fn events(rng: &mut Rng) -> Vec<CounterEvent> {
    let mut ids: Vec<u64> = (0..rng.below(4)).map(|_| rng.below(6)).collect();
    ids.sort_unstable();
    if rng.chance(9, 10) {
        ids.dedup();
    }
    let weights = [-2, 1, 3];
    ids.into_iter()
        .map(|event| CounterEvent {
            event,
            weight: delta(weights[(event % 3) as usize] * if rng.chance(1, 20) { 2 } else { 1 }),
        })
        .collect()
}

fn sides(rng: &mut Rng) -> FieldSides {
    let base = image(rng);
    let target = if rng.chance(1, 3) {
        base.clone()
    } else {
        image(rng)
    };
    let source = if rng.chance(1, 3) {
        base.clone()
    } else {
        image(rng)
    };
    let tags = (0..rng.below(5))
        .map(|tag| TagPresence {
            tag,
            base: rng.chance(1, 2),
            target: rng.chance(1, 2),
            source: rng.chance(1, 2),
        })
        .collect();
    FieldSides {
        base,
        target,
        source,
        base_count: delta(rng.range(0, 6) as i64 - 3),
        target_events: events(rng),
        source_events: events(rng),
        minimum: delta(-6),
        maximum: delta(6),
        tags,
        verdict: verdict(rng),
        exchanged_verdict: verdict(rng),
        writes: law_oracle::writes(rng),
        presence: law_oracle::presence(rng),
        entries: law_oracle::entries(rng),
    }
}

/// Every policy: the documented result, determinism, and the algebraic
/// laws checked directly on the reconciler.
fn field_laws(rng: &mut Rng, step: usize, trace: &mut Trace) {
    let sides = sides(rng);
    trace.op(step, format_args!("field laws over {sides:?}"));
    for policy in POLICIES {
        let outcome = reconcile_field(policy, &sides);
        assert_eq!(
            reconcile_field(policy, &sides),
            outcome,
            "{policy:?} is deterministic"
        );
        assert_eq!(
            resolved(policy, &sides, &outcome),
            expected(policy, &sides),
            "{policy:?} contract"
        );
        let images = matches!(
            policy,
            MergePolicy::FailOnConflict | MergePolicy::Custom(CustomPolicyLaws::Symmetric)
        );
        if images && outcome == FieldOutcome::Source {
            // Only a comparator that decides alone may name an equal source.
            assert_ne!(
                sides.source, sides.target,
                "{policy:?}: `Source` differs from the target"
            );
        }
        let swapped = exchanged(&sides);
        assert_eq!(
            resolved(policy, &swapped, &reconcile_field(policy, &swapped)),
            resolved(policy, &sides, &outcome),
            "{policy:?} is symmetric"
        );
    }
    let biased = MergePolicy::Custom(CustomPolicyLaws::TargetBiased);
    assert_eq!(
        resolve(&sides, &reconcile_field(biased, &sides)),
        expected(biased, &sides),
        "TargetBiased contract"
    );
    idempotence(&sides);
    base_agreement(&sides);
}

/// Several merge bases agree exactly when they all answer the same.
fn bases_agree(rng: &mut Rng, step: usize, trace: &mut Trace) {
    let pool = [
        FieldOutcome::Target,
        FieldOutcome::Source,
        FieldOutcome::BothModified,
        FieldOutcome::Count(delta(2)),
        FieldOutcome::Count(delta(3)),
        FieldOutcome::Members(vec![1, 2]),
        FieldOutcome::Members(vec![2, 1]),
        FieldOutcome::Entries(vec![SetEntry { member: 1, tag: 0 }]),
        FieldOutcome::Entries(vec![SetEntry { member: 1, tag: 1 }]),
    ];
    let outcomes: Vec<FieldOutcome> = (0..rng.below(4))
        .map(|_| {
            rng.pick(&pool)
                .expect("a pick from a non-empty pool")
                .clone()
        })
        .collect();
    trace.op(step, format_args!("bases agree over {outcomes:?}"));
    let agree = !outcomes.is_empty() && outcomes.windows(2).all(|w| w[0] == w[1]);
    assert_eq!(
        check_all_bases_agree(&outcomes),
        agree,
        "all-bases agreement"
    );
}

type Map = BTreeMap<u8, Vec<u8>>;

/// A map merged key by key: one-sided changes compose losslessly, the
/// conflict set is exactly the keys both sides changed differently, and
/// both merge directions agree.
fn map_merge(rng: &mut Rng, step: usize, trace: &mut Trace) {
    let keys = rng.range(1, 12) as u8;
    let mut base = Map::new();
    for key in 0..keys {
        if let Some(value) = image(rng) {
            base.insert(key, value);
        }
    }
    let edit = |rng: &mut Rng, map: &Map| {
        let mut map = map.clone();
        for _ in 0..rng.below(5) {
            let key = rng.below(u64::from(keys)) as u8;
            match image(rng) {
                Some(value) => map.insert(key, value),
                None => map.remove(&key),
            };
        }
        map
    };
    let (target, source) = (edit(rng, &base), edit(rng, &base));
    trace.op(
        step,
        format_args!("map merge base={base:?} target={target:?} source={source:?}"),
    );
    let merge = |target: &Map, source: &Map| {
        let mut merged = Map::new();
        let mut conflicts = Vec::new();
        for key in 0..keys {
            let sides = FieldSides {
                base: base.get(&key).cloned(),
                target: target.get(&key).cloned(),
                source: source.get(&key).cloned(),
                ..FieldSides::default()
            };
            match resolve(
                &sides,
                &reconcile_field(MergePolicy::FailOnConflict, &sides),
            ) {
                Resolved::Image(Some(value)) => drop(merged.insert(key, value)),
                Resolved::Image(None) => {}
                Resolved::Refused(_) => conflicts.push(key),
                other => panic!("a plain value resolved to {other:?}"),
            }
        }
        (merged, conflicts)
    };
    let (merged, conflicts) = merge(&target, &source);
    assert_eq!(
        merge(&source, &target),
        (merged.clone(), conflicts.clone()),
        "map merge is symmetric"
    );
    for key in 0..keys {
        let (b, t, s) = (base.get(&key), target.get(&key), source.get(&key));
        let contested = t != b && s != b && t != s;
        assert_eq!(
            conflicts.contains(&key),
            contested,
            "key {key} conflicts iff both sides changed it differently"
        );
        if !contested {
            let want = if t != b { t } else { s };
            assert_eq!(
                merged.get(&key),
                want,
                "key {key}: a one-sided change survives the merge"
            );
        }
    }
}

/// A plan's digest depends on what it decides, never on build order.
fn plan_digest(rng: &mut Rng, step: usize, trace: &mut Trace) {
    let commit = |rng: &mut Rng| CommitId::from_bytes([rng.below(4) as u8; 32]);
    let (target, source) = (commit(rng), commit(rng));
    let bases: Vec<CommitId> = (0..rng.range(1, 4)).map(|_| commit(rng)).collect();
    let mut resolutions: Vec<(Vec<u8>, Vec<u8>)> = (0..rng.below(6))
        .map(|i| (vec![i as u8, 7], rng.bytes(3)))
        .collect();
    trace.op(
        step,
        format_args!(
            "plan digest bases={} resolutions={}",
            bases.len(),
            resolutions.len()
        ),
    );
    let build = |bases: &[CommitId], resolutions: &[(Vec<u8>, Vec<u8>)]| {
        let mut plan = MergePlan::new(target, source, bases);
        for (subject, resolution) in resolutions {
            plan.resolve(subject, resolution)
                .expect("distinct subjects");
        }
        plan
    };
    let plan = build(&bases, &resolutions);
    let mut shuffled_bases = bases.clone();
    shuffled_bases.push(bases[rng.index(bases.len())]);
    shuffled_bases.reverse();
    resolutions.reverse();
    let rebuilt = build(&shuffled_bases, &resolutions);
    assert_eq!(
        rebuilt.digest(),
        plan.digest(),
        "digest ignores base order, duplicates and resolution order"
    );
    assert_eq!(rebuilt, plan, "plans that decide the same are equal");
    if let Some((subject, _)) = resolutions.first() {
        let mut again = rebuilt.clone();
        assert_eq!(
            again.resolve(subject, b"other"),
            Err(Error::DuplicatePlanSubject),
            "a subject is resolved once"
        );
        let mut changed = build(&bases, &resolutions[1..]);
        changed
            .resolve(subject, b"a different decision")
            .expect("fresh subject");
        assert_ne!(
            changed.digest(),
            plan.digest(),
            "a different decision changes the digest"
        );
    }
}
