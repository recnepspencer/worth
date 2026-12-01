//! Every verdict on a workflow instance and on every small piece of its evidence, as
//! a conformance trace for the proved Lean model (`WorkflowMerge`).
//!
//! With `WORTH_SEMANTIC_GIT_TRACE_DIR=<dir>` the lines are written to
//! `<dir>/workflows.ndjson`, which `lake exe conformance` in
//! `proofs/lean/semantic_git` checks.
use std::collections::BTreeSet;
use std::fmt::Write as _;

use worth_merge_algebra::workflow::{
    decide_workflow, evidence_stale, EvidenceSides, WorkflowSides, WorkflowVerdict,
};

/// Revisions enough for all four to differ.
const REVISIONS: u64 = 4;

fn sides(bits: u8) -> WorkflowSides {
    let bit = |at: u8| bits >> at & 1 == 1;
    WorkflowSides {
        target_changed: bit(0),
        source_changed: bit(1),
        converged: bit(2),
        displaced: bit(3),
        stale: bit(4),
    }
}

const fn name(verdict: WorkflowVerdict) -> &'static str {
    match verdict {
        WorkflowVerdict::Keep => "keep",
        WorkflowVerdict::Carry => "carry",
        WorkflowVerdict::Diverged => "diverged",
        WorkflowVerdict::EvidenceStale => "evidence_stale",
    }
}

fn every_evidence() -> impl Iterator<Item = EvidenceSides> {
    (0..REVISIONS.pow(4) * 4).map(|index| {
        let digit = |at: u32| index / REVISIONS.pow(at) % REVISIONS;
        EvidenceSides {
            stamp: digit(0),
            holder: digit(1),
            other: digit(2),
            base: digit(3),
            carried: digit(4) & 1 == 1,
            approved: digit(4) & 2 == 2,
        }
    })
}

#[test]
fn every_workflow_verdict_is_traced_for_the_lean_model() {
    let (mut trace, mut verdicts, mut standing) = (String::new(), BTreeSet::new(), BTreeSet::new());
    for bits in 0..32 {
        let of = sides(bits);
        let verdict = name(decide_workflow(of));
        verdicts.insert(verdict);
        writeln!(
            trace,
            "{{\"sides\":[{},{},{},{},{}],\"verdict\":\"{verdict}\"}}",
            of.target_changed, of.source_changed, of.converged, of.displaced, of.stale
        )
        .unwrap();
    }
    for of in every_evidence() {
        let stale = evidence_stale(of);
        standing.insert((of.holder == of.stamp, of.carried, of.approved, stale));
        writeln!(
            trace,
            "{{\"revisions\":[{},{},{},{}],\"carried\":{},\"approved\":{},\"stale\":{stale}}}",
            of.stamp, of.holder, of.other, of.base, of.carried, of.approved
        )
        .unwrap();
    }
    let expected = ["carry", "diverged", "evidence_stale", "keep"];
    assert_eq!(verdicts, BTreeSet::from(expected));
    // Evidence that fell and is carried with its approval is stale whatever else
    // holds, and what is not carried never is. Every other case goes both ways.
    assert_eq!(standing.len(), 16 - 3);
    if let Some(dir) = std::env::var_os("WORTH_SEMANTIC_GIT_TRACE_DIR") {
        let path = std::path::Path::new(&dir).join("workflows.ndjson");
        std::fs::write(path, trace).unwrap();
    }
}
