//! Every verdict on a workflow instance and on every standing of its evidence, as
//! a conformance trace for the proved Lean model (`WorkflowMerge`).
//!
//! With `WORTH_SEMANTIC_GIT_TRACE_DIR=<dir>` the lines are written to
//! `<dir>/workflows.ndjson`, which `lake exe conformance` in
//! `proofs/lean/semantic_git` checks.
use std::collections::BTreeSet;
use std::fmt::Write as _;

use worth_merge_algebra::causal_recompute::{
    select_affected_outputs, verify_causal_read_set_currency,
};
use worth_merge_algebra::conditional_node_merge::{
    reconcile_active_arm, retire_inactive_arm_projection,
};
use worth_merge_algebra::workflow::{
    decide_workflow, evidence_stale, EvidenceSides, WorkflowSides, WorkflowVerdict,
};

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

fn evidence(bits: u8) -> EvidenceSides {
    let bit = |at: u8| bits >> at & 1 == 1;
    EvidenceSides {
        holder_stands: bit(0),
        other_stands: bit(1),
        other_changed: bit(2),
        holder_rewrites: bit(3),
        other_rewrites: bit(4),
        joined: bit(5),
        carried: bit(6),
        approved: bit(7),
    }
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
    for bits in 0..=u8::MAX {
        let of = evidence(bits);
        let stale = evidence_stale(of);
        standing.insert((of.holder_stands, of.carried, of.approved, stale));
        writeln!(
            trace,
            "{{\"evidence\":[{},{},{},{},{},{},{},{}],\"stale\":{stale}}}",
            of.holder_stands,
            of.other_stands,
            of.other_changed,
            of.holder_rewrites,
            of.other_rewrites,
            of.joined,
            of.carried,
            of.approved
        )
        .unwrap();
    }
    let expected = ["carry", "diverged", "evidence_stale", "keep"];
    assert_eq!(verdicts, BTreeSet::from(expected));
    // Evidence that fell and is carried with its approval is stale whatever else
    // holds. Every other case goes both ways.
    assert_eq!(standing.len(), 16 - 1);
    trace_read_currency(&mut trace);
    trace_conditional_projections(&mut trace);
    trace_affected_outputs(&mut trace);
    if let Some(dir) = std::env::var_os("WORTH_SEMANTIC_GIT_TRACE_DIR") {
        let path = std::path::Path::new(&dir).join("workflows.ndjson");
        std::fs::write(path, trace).unwrap();
    }
}

fn trace_read_currency(trace: &mut String) {
    let images = [None, Some(vec![]), Some(vec![1]), Some(vec![1, 2])];
    let mut sets = vec![vec![]];
    for image in &images {
        sets.push(vec![image.clone()]);
        for next in &images {
            sets.push(vec![image.clone(), next.clone()]);
        }
    }
    for original in &sets {
        for merged in &sets {
            let current = verify_causal_read_set_currency(original, merged);
            assert_eq!(current, original == merged);
            let (original, merged) = (format_read_set(original), format_read_set(merged));
            writeln!(
                trace,
                "{{\"original\":{original},\"merged\":{merged},\"current\":{current}}}"
            )
            .unwrap();
        }
    }
}

fn format_read_set(set: &[Option<Vec<u8>>]) -> String {
    let images: Vec<_> = set
        .iter()
        .map(|image| match image {
            None => "null".to_owned(),
            Some(bytes) => format!(
                "[{}]",
                bytes
                    .iter()
                    .map(u8::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        })
        .collect();
    format!("[{}]", images.join(","))
}

fn trace_conditional_projections(trace: &mut String) {
    let arms = [None, Some(0), Some(1)];
    let projections: [&[(u64, u64)]; 4] =
        [&[], &[(0, 3)], &[(1, 4)], &[(1, 4), (0, 3), (1, 5), (1, 4)]];
    for previous in arms {
        for condition in arms {
            for rows in projections {
                let (selected, retired) = reconcile_active_arm(previous, condition);
                let kept = retire_inactive_arm_projection(rows, selected);
                assert_eq!(selected, condition);
                assert_eq!(retired, previous.filter(|arm| Some(*arm) != condition));
                assert_eq!(
                    kept,
                    rows.iter()
                        .copied()
                        .filter(|row| Some(row.0) == condition)
                        .collect::<Vec<_>>()
                );
                writeln!(
                    trace,
                    "{{\"previous_arm\":{},\"condition\":{},\"selected_arm\":{},\"retired_arm\":{},\"rows\":{},\"kept\":{}}}",
                    format_arm(previous),
                    format_arm(condition),
                    format_arm(selected),
                    format_arm(retired),
                    format_projection(rows),
                    format_projection(&kept),
                ).unwrap();
            }
        }
    }
}

fn format_arm(arm: Option<u64>) -> String {
    arm.map_or_else(|| "null".to_owned(), |arm| arm.to_string())
}

fn format_projection(rows: &[(u64, u64)]) -> String {
    let rows: Vec<_> = rows
        .iter()
        .map(|(arm, id)| format!("[{arm},{id}]"))
        .collect();
    format!("[{}]", rows.join(","))
}

fn trace_affected_outputs(trace: &mut String) {
    for graph in 0..64u32 {
        let mut bit = 0;
        let parents: Vec<Vec<usize>> = (0..4)
            .map(|node| {
                (0..node)
                    .filter(|_| {
                        let connected = graph & (1 << bit) != 0;
                        bit += 1;
                        connected
                    })
                    .collect()
            })
            .collect();
        for edits in 0..16u32 {
            let changed: Vec<bool> = (0..4).map(|node| edits & (1 << node) != 0).collect();
            let selected = select_affected_outputs(&changed, &parents).unwrap();
            let selected = selected
                .iter()
                .map(bool::to_string)
                .collect::<Vec<_>>()
                .join(",");
            writeln!(
                trace,
                "{{\"graph\":{graph},\"edits\":{edits},\"affected\":[{selected}]}}"
            )
            .unwrap();
        }
    }
    assert_eq!(
        select_affected_outputs(
            &[true, false, false, false],
            &[vec![], vec![0], vec![1], vec![]]
        ),
        Some(vec![true, true, true, false])
    );
    for (changed, parents) in [
        (vec![], vec![vec![]]),
        (vec![true], vec![vec![0]]),
        (vec![false, true], vec![vec![1], vec![]]),
    ] {
        assert_eq!(select_affected_outputs(&changed, &parents), None);
    }
}
