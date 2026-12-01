//! Every pick and revert of a seeded edge, and every disclosure of a seeded scope,
//! as a conformance trace for the proved Lean models (`MergeAlgebra.DirectedPatch`,
//! `DiffNonInterference`).
//!
//! With `WORTH_SEMANTIC_GIT_TRACE_DIR=<dir>` the lines are written to
//! `<dir>/patches.ndjson`, which `lake exe conformance` in
//! `proofs/lean/semantic_git` checks.
use std::collections::BTreeSet;
use std::fmt::Write as _;

use worth_merge_algebra::disclosure::{
    check_predeclared, classify_visible, Disclosure, VisibleAnswer,
};
use worth_merge_algebra::reconciler::{
    apply_directed_patch, compensate_patch, patched_presence, Compensation, CounterEvent,
    FieldSides, PatchedCount, PatchedTag,
};
use worth_merge_algebra::SignedDelta;

use crate::conformance_trace::{events, image_json, number, outcome, verdict_json, Seed, POLICIES};

/// One edge of one field, and what a target holds of it.
struct Edge {
    sides: FieldSides,
    count: PatchedCount,
    tags: Vec<PatchedTag>,
    fresh: u64,
}

impl Seed {
    fn edge(&mut self) -> Edge {
        let mut added: Vec<_> = (0..self.below(4))
            .map(|event| CounterEvent {
                event,
                weight: SignedDelta::from_i64(self.small()),
            })
            .collect();
        let total: i128 = added.iter().map(|event| number(event.weight)).sum();
        let parent = i128::from(self.small());
        // Now and then the events do not account for the change, or are out of
        // order, or leave no rank above them.
        let lost = i128::from(self.below(12) == 0);
        if self.below(12) == 0 {
            added.reverse();
        }
        let held = (0..4).filter(|_| self.below(3) == 0).collect();
        let tags: Vec<_> = (0..self.below(4))
            .map(|tag| PatchedTag {
                tag,
                parent: self.coin(),
                commit: self.coin(),
                target: self.coin(),
                seen: self.coin(),
            })
            .collect();
        let fresh = match self.below(10) {
            0 => self.below(3),
            1 => u64::MAX - self.below(2),
            _ => 4,
        };
        Edge {
            sides: FieldSides {
                base: self.image(),
                target: self.image(),
                source: self.image(),
                base_count: SignedDelta::ZERO,
                target_events: Vec::new(),
                source_events: Vec::new(),
                minimum: SignedDelta::from_i64(-6),
                maximum: SignedDelta::from_i64(6),
                tags: patched_presence(&tags),
                verdict: self.verdict(),
                exchanged_verdict: self.verdict(),
            },
            count: PatchedCount {
                parent: SignedDelta::from_i128(parent),
                commit: SignedDelta::from_i128(parent + total + lost),
                target: SignedDelta::from_i64(self.small()),
                events: added,
                held,
            },
            tags,
            fresh,
        }
    }

    fn scope(&mut self) -> Vec<u64> {
        (0..4).filter(|_| self.coin()).collect()
    }
}

fn compensation(taken: &Compensation) -> (String, String) {
    let bare = |name: &str| (name.to_owned(), format!("[\"{name}\"]"));
    match taken {
        Compensation::State(decided) => {
            let (name, spelled) = outcome(decided);
            (format!("state {name}"), format!("[\"state\",{spelled}]"))
        }
        Compensation::Count { count, events: by } => (
            "count".to_owned(),
            format!("[\"count\",{},{}]", number(*count), events(by)),
        ),
        Compensation::Members { kept, fresh } => (
            "members".to_owned(),
            format!("[\"members\",{kept:?},{fresh:?}]"),
        ),
        Compensation::CounterOutOfRange => bare("counter_out_of_range"),
        Compensation::HistoryUnavailable => bare("history_unavailable"),
        Compensation::RevertDisallowedByPolicy => bare("revert_disallowed_by_policy"),
    }
}

fn row(edge: &Edge, patched: &[String]) -> String {
    let (sides, count) = (&edge.sides, &edge.count);
    let tags: Vec<_> = edge
        .tags
        .iter()
        .map(|tag| {
            format!(
                "[{},{},{},{},{}]",
                tag.tag, tag.parent, tag.commit, tag.target, tag.seen
            )
        })
        .collect();
    format!(
        r#"{{"parent":{},"target":{},"commit":{},"counts":[{},{},{},{},{}],"events":{},"held":{:?},"tags":[{}],"fresh":{},"verdicts":[{},{}],"patched":[{}]}}"#,
        image_json(&sides.base),
        image_json(&sides.target),
        image_json(&sides.source),
        number(count.parent),
        number(count.commit),
        number(count.target),
        number(sides.minimum),
        number(sides.maximum),
        events(&count.events),
        count.held,
        tags.join(","),
        edge.fresh,
        verdict_json(sides.verdict),
        verdict_json(sides.exchanged_verdict),
        patched.join(","),
    )
}

#[test]
fn every_policy_applies_and_compensates_to_every_outcome_it_declares() {
    let mut seed = Seed(0xd1b5_4a32_d192_ed03);
    let mut trace = String::new();
    let mut reached = BTreeSet::new();
    for _ in 0..900 {
        let edge = seed.edge();
        let undone = FieldSides {
            base: edge.sides.source.clone(),
            source: edge.sides.base.clone(),
            ..edge.sides.clone()
        };
        let mut patched = Vec::new();
        for (name, policy) in POLICIES {
            let (applied, spelled) =
                outcome(&apply_directed_patch(policy, &edge.sides, &edge.count));
            let taken = compensate_patch(policy, &undone, &edge.count, &edge.tags, edge.fresh);
            let (compensated, opposite) = compensation(&taken);
            reached.insert(format!("{name} {applied}"));
            reached.insert(format!("opposite {name} {compensated}"));
            patched.push(format!("[\"{name}\",{spelled},{opposite}]"));
        }
        writeln!(trace, "{}", row(&edge, &patched)).unwrap();

        let (declared, granted) = (seed.scope(), seed.scope());
        let admitted = check_predeclared(&declared, &granted) == Disclosure::Admitted;
        reached.insert(format!("admitted {admitted}"));
        writeln!(
            trace,
            r#"{{"declared":{declared:?},"granted":{granted:?},"admitted":{admitted}}}"#
        )
        .unwrap();
        let (whole, unchanged, reported) = (seed.coin(), seed.coin(), seed.below(3));
        let answer = classify_visible(whole, unchanged, reported as usize);
        let current = answer == VisibleAnswer::AlreadyCurrent;
        reached.insert(format!("current {current}"));
        writeln!(
            trace,
            r#"{{"whole":{whole},"unchanged":{unchanged},"reported":{reported},"current":{current}}}"#
        )
        .unwrap();
    }
    for bits in 0..64_u8 {
        use worth_merge_algebra::rebac_merge_gate::{
            carries_emergency_elevation, reject_emergency_elevation,
        };
        let evidence = |offset: u8| {
            let kind = |bit: u8| bits & (1_u8 << (offset + bit)) != 0;
            [kind(0), kind(1), kind(2)]
        };
        let (before, after) = (evidence(0), evidence(3));
        let carries = |[elevation, review, matches]: [bool; 3]| {
            carries_emergency_elevation(elevation, review, matches)
        };
        let refused = reject_emergency_elevation(carries(before) || carries(after));
        writeln!(
            trace,
            r#"{{"elevation_before":{before:?},"elevation_after":{after:?},"elevation_refused":{refused}}}"#
        )
        .unwrap();
    }
    for expected in [
        "fail_on_conflict both_modified",
        "monotonic_counter count",
        "monotonic_counter history_unavailable",
        "union_only set_removal_forbidden",
        "set_conflict concurrent_add_remove",
        "opposite monotonic_counter count",
        "opposite monotonic_counter counter_out_of_range",
        "opposite set_conflict members",
        "opposite set_conflict history_unavailable",
        "opposite union_only revert_disallowed_by_policy",
        "opposite fail_on_conflict state source",
        "opposite custom_symmetric state asymmetric_comparator",
        "admitted true",
        "admitted false",
        "current true",
        "current false",
    ] {
        assert!(reached.contains(expected), "{expected} is reached");
    }
    if let Some(dir) = std::env::var_os("WORTH_SEMANTIC_GIT_TRACE_DIR") {
        let path = std::path::Path::new(&dir).join("patches.ndjson");
        std::fs::write(path, trace).unwrap();
    }
}

/// `0 -> i128::MIN -> 0`, in a column of 128 bits: the compensating weight is one
/// no `i128` holds. The inverse triple of the same change leaves it as it was.
#[test]
fn the_least_i128_is_compensated_exactly() {
    let least = SignedDelta::from_i128(i128::MIN);
    let change = CounterEvent {
        event: 0,
        weight: least,
    };
    let count = PatchedCount {
        parent: SignedDelta::ZERO,
        commit: least,
        target: least,
        events: vec![change],
        held: Vec::new(),
    };
    let mut sides = Seed(1).edge().sides;
    (sides.minimum, sides.maximum) = (least, SignedDelta::from_i128(i128::MAX));
    let policy = worth_merge_algebra::reconciler::MergePolicy::MonotonicCounter;
    let taken = compensate_patch(policy, &sides, &count, &Vec::new(), 1);
    let Compensation::Count { count, events } = taken else {
        panic!("the change is compensated: {taken:?}");
    };
    assert_eq!(count, SignedDelta::ZERO);
    let [opposite] = events.as_slice() else {
        panic!("one event is compensated by one: {events:?}");
    };
    assert_eq!((opposite.event, opposite.weight.magnitude), (1, 1 << 127));
    assert_eq!(opposite.weight.to_i128(), None, "beyond i128, and exact");
}
