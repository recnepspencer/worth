//! Every answer of the reach, grant and custody gates, as a conformance trace for
//! the proved Lean models (`RebacMergeSoundness`, `PlatformCustodySoundness`).
//!
//! With `WORTH_SEMANTIC_GIT_TRACE_DIR=<dir>` the lines are written to
//! `<dir>/gates.ndjson`, which `lake exe conformance` in `proofs/lean/semantic_git`
//! checks.
use std::collections::BTreeSet;
use std::fmt::Write as _;

use worth_merge_algebra::custody_gate::{
    check_aftermath_rewind, check_aftermath_settled, check_effect_rewind,
    check_obligation_participant, check_outbound_dispatch_settled, check_program_epoch,
    CustodyVerdict, ProgramEpoch,
};
use worth_merge_algebra::rebac_merge_gate::{
    check_subject_reach, detect_grant_mutation, unreached_subjects, GrantStanding, SubjectReach,
};
use worth_merge_algebra::structural_merge::{
    compute_merge_footprint_delta, preserve_parent_child_ownership,
};

fn structural_lines(trace: &mut String) {
    for child in [false, true] {
        for parent in [false, true] {
            let kept = preserve_parent_child_ownership(child, parent);
            writeln!(
                trace,
                "{{\"ownership\":[{child},{parent}],\"kept_edge\":{kept}}}"
            )
            .unwrap();
        }
    }
    for before in [false, true] {
        for after in [false, true] {
            for equal in [false, true] {
                let delta = compute_merge_footprint_delta(before, after, equal);
                writeln!(
                    trace,
                    "{{\"footprint\":[{before},{after},{equal}],\"delta\":\"{delta:?}\"}}"
                )
                .unwrap();
            }
        }
    }
}

/// Every list of verdicts of at most `longest` entries.
fn every_list(longest: usize) -> Vec<Vec<bool>> {
    let mut lists = Vec::new();
    for len in 0..=longest {
        for bits in 0..1_u32 << len {
            lists.push((0..len).map(|at| bits >> at & 1 == 1).collect());
        }
    }
    lists
}

fn list(values: &[bool]) -> String {
    let shown: Vec<String> = values.iter().map(bool::to_string).collect();
    format!("[{}]", shown.join(","))
}

const fn custody(verdict: CustodyVerdict) -> &'static str {
    match verdict {
        CustodyVerdict::AftermathUnsettled => "aftermath_unsettled",
        CustodyVerdict::AftermathCannotRewind => "aftermath_cannot_rewind",
        CustodyVerdict::Admitted => "admitted",
        CustodyVerdict::ObligationUnsettled => "obligation_unsettled",
        CustodyVerdict::ProgramVersionMismatch => "program_version_mismatch",
        CustodyVerdict::ExternalDispatchUnsettled => "external_dispatch_unsettled",
        CustodyVerdict::ExternalEffectCannotRewind => "external_effect_cannot_rewind",
    }
}

/// The reach and grant lines.
fn rebac_lines(trace: &mut String, seen: &mut BTreeSet<&'static str>) {
    for reached in every_list(4) {
        let within = check_subject_reach(&reached) == SubjectReach::WithinReach;
        seen.insert(if within { "within" } else { "insufficient" });
        let unreached: Vec<String> = (unreached_subjects(&reached).iter())
            .map(usize::to_string)
            .collect();
        let line = format!(
            "{{\"reached\":{},\"within\":{within},\"unreached\":[{}]}}",
            list(&reached),
            unreached.join(",")
        );
        writeln!(trace, "{line}").unwrap();
    }
    for kept in every_list(4) {
        let stale = detect_grant_mutation(&kept) == GrantStanding::Stale;
        seen.insert(if stale { "stale" } else { "standing" });
        writeln!(trace, "{{\"kept\":{},\"stale\":{stale}}}", list(&kept)).unwrap();
    }
}

/// The custody lines.
fn custody_lines(trace: &mut String, seen: &mut BTreeSet<&'static str>) {
    let epochs = [false, true]
        .into_iter()
        .flat_map(|rostered| (0..3).map(move |rank| ProgramEpoch { rostered, rank }));
    for target in epochs.clone() {
        for source in epochs.clone() {
            let verdict = custody(check_program_epoch(target, source));
            seen.insert(verdict);
            let line = format!(
                "{{\"target\":[{},{}],\"source\":[{},{}],\"verdict\":\"{verdict}\"}}",
                target.rostered, target.rank, source.rostered, source.rank
            );
            writeln!(trace, "{line}").unwrap();
        }
    }
    for in_flight in [false, true] {
        let verdict = custody(check_outbound_dispatch_settled(in_flight));
        seen.insert(verdict);
        writeln!(
            trace,
            "{{\"in_flight\":{in_flight},\"verdict\":\"{verdict}\"}}"
        )
        .unwrap();
    }
    for reverting in [false, true] {
        for sent in [false, true] {
            let verdict = custody(check_effect_rewind(reverting, sent));
            seen.insert(verdict);
            let line = format!("{{\"rewind\":[{reverting},{sent}],\"verdict\":\"{verdict}\"}}");
            writeln!(trace, "{line}").unwrap();
        }
    }
    for target_open in [false, true] {
        for source_open in [false, true] {
            let verdict = custody(check_obligation_participant(target_open, source_open));
            seen.insert(verdict);
            writeln!(
                trace,
                "{{\"obligations\":[{target_open},{source_open}],\"verdict\":\"{verdict}\"}}"
            )
            .unwrap();
        }
    }
    for (key, gate) in [
        (
            "aftermath",
            check_aftermath_settled as fn(bool, bool) -> CustodyVerdict,
        ),
        ("aftermath_rewind", check_aftermath_rewind),
    ] {
        for first in [false, true] {
            for second in [false, true] {
                let verdict = custody(gate(first, second));
                seen.insert(verdict);
                writeln!(
                    trace,
                    "{{\"{key}\":[{first},{second}],\"verdict\":\"{verdict}\"}}"
                )
                .unwrap();
            }
        }
    }
}

#[test]
fn every_reach_grant_and_custody_answer_is_traced_for_the_lean_model() {
    let (mut trace, mut seen) = (String::new(), BTreeSet::new());
    rebac_lines(&mut trace, &mut seen);
    custody_lines(&mut trace, &mut seen);
    structural_lines(&mut trace);
    let expected = [
        "admitted",
        "aftermath_cannot_rewind",
        "aftermath_unsettled",
        "external_dispatch_unsettled",
        "external_effect_cannot_rewind",
        "insufficient",
        "obligation_unsettled",
        "program_version_mismatch",
        "stale",
        "standing",
        "within",
    ];
    assert_eq!(seen, BTreeSet::from(expected), "every answer is traced");
    // 31 verdict lists each for reach and grants, 36 epoch pairs, two dispatch
    // standings, four effect rewinds, four obligation pairs, four aftermath
    // pairs, four aftermath rewinds, four ownerships and eight footprints.
    assert_eq!(
        trace.lines().count(),
        31 + 31 + 36 + 2 + 4 + 4 + 4 + 4 + 4 + 8
    );
    if let Some(dir) = std::env::var_os("WORTH_SEMANTIC_GIT_TRACE_DIR") {
        let path = std::path::Path::new(&dir).join("gates.ndjson");
        std::fs::write(path, trace).unwrap();
    }
}
