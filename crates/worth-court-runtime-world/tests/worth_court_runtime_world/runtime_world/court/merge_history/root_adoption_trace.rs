//! Every way the serving root is, or is not, moved to another branch, with the
//! first-parent edges each verdict read, written for the Lean conformance
//! executable (`proofs/lean/semantic_git`, `WorkspaceRefPreserved`) to
//! `<WORTH_SEMANTIC_GIT_TRACE_DIR>/root_adoption.ndjson`.
use std::fmt::Write as _;

use super::{close, fork, merge, publish, Court};
use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::*;

fn verdict(result: &Result<(), ProductRootAdoptionDenial>) -> &'static str {
    match result {
        Ok(()) => "adopted",
        Err(ProductRootAdoptionDenial::RootReplaced) => "root_replaced",
        Err(ProductRootAdoptionDenial::CandidateSourceMismatch) => "candidate_source_mismatch",
        Err(other) => panic!("an adoption is refused only as the trace names: {other:?}"),
    }
}

/// The mainline edges along each observed branch's retained history.
fn edges(court: &Court, heads: &[&ProductBranchObservation]) -> String {
    let funding = crate::test_execution_policy::serial_request();
    let mut found = Vec::new();
    for head in heads {
        let traced = court
            .world
            .observation_port()
            .trace_product_branch_ancestry(
                &ExecutionRequest::serial(&funding),
                head.lifecycle_incarnation(),
                std::num::NonZeroUsize::new(64),
            )
            .unwrap();
        for commit in traced.commits() {
            if let Some(mainline) = commit.parent().mainline() {
                found.push(format!(
                    "[{},{}]",
                    commit.identity().ordinal(),
                    mainline.ordinal()
                ));
            }
        }
    }
    found.join(",")
}

#[allow(clippy::too_many_arguments)]
fn line(
    trace: &mut String,
    case: &str,
    edges: String,
    current: bool,
    (expected, candidate): (&ProductBranchObservation, &ProductBranchObservation),
    forked: bool,
    result: &str,
    kept: bool,
) {
    writeln!(
        trace,
        r#"{{"case":"{case}","edges":[{edges}],"root_is_expected":{current},"expected_head":{},"candidate_head":{},"fork":{forked},"result":"{result}","replaced_head_kept":{kept}}}"#,
        expected.selected_commit().ordinal(),
        candidate.selected_commit().ordinal(),
    )
    .unwrap();
}

#[test]
fn the_root_moves_only_forward_along_first_parents_and_keeps_what_it_replaced() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let court = Court::compile();
    let trace = adoptions(&court, &request);
    court.finish();
    for word in ["adopted", "root_replaced", "candidate_source_mismatch"] {
        assert!(trace.contains(word), "no adoption was {word}");
    }
    if let Some(dir) = std::env::var_os("WORTH_SEMANTIC_GIT_TRACE_DIR") {
        std::fs::write(
            std::path::Path::new(&dir).join("root_adoption.ndjson"),
            trace,
        )
        .unwrap();
    }
}

/// Each case, with every branch but the root ended and every observation
/// released when it returns.
fn adoptions(court: &Court, request: &ExecutionRequest<'_, '_>) -> String {
    let branches = court.world.branch_port();
    let mut trace = String::new();
    let first = publish(court, &court.bootstrap(), "1");

    // A branch sharing the root's commit replaces the reference only.
    let same = fork(court, request, &first, "same");
    let result = branches.adopt_product_root(request, &first, &same);
    let kept = court.observe(&first).selected_commit() == first.selected_commit();
    let observed = edges(court, &[&first, &same]);
    line(
        &mut trace,
        "fork",
        observed,
        true,
        (&first, &same),
        true,
        verdict(&result),
        kept,
    );
    let first = court.observe(&first);
    let root = court.observe(&same);

    // A gesture whose first parent is the root's head moves the root forward.
    let gesture = publish(court, &fork(court, request, &root, "gesture"), "2");
    let result = branches.adopt_product_root(request, &root, &gesture);
    let kept = court.observe(&root).selected_commit() == root.selected_commit();
    let observed = edges(court, &[&root, &gesture]);
    line(
        &mut trace,
        "gesture",
        observed,
        true,
        (&root, &gesture),
        false,
        verdict(&result),
        kept,
    );
    let replaced = court.observe(&root);
    let root = court.observe(&gesture);

    // The reference it replaced is no longer the root.
    let late = publish(court, &fork(court, request, &root, "late"), "3");
    let result = branches.adopt_product_root(request, &replaced, &late);
    let observed = edges(court, &[&replaced, &late]);
    line(
        &mut trace,
        "stale",
        observed,
        false,
        (&replaced, &late),
        false,
        verdict(&result),
        true,
    );

    // A candidate that holds the root's head only as a merged parent.
    let side = publish(court, &fork(court, request, &root, "side"), "4");
    let side_edge = edges(court, &[&side]);
    let root = publish(court, &root, "5");
    let merged = merge(court, &side, &root, "6");
    let result = branches.adopt_product_root(request, &root, &merged);
    let kept = court.observe(&root).selected_commit() == root.selected_commit();
    let observed = format!("{},{side_edge}", edges(court, &[&root, &merged]));
    line(
        &mut trace,
        "second_parent",
        observed,
        true,
        (&root, &merged),
        false,
        verdict(&result),
        kept,
    );

    close(court, request, &[&first, &replaced, &late, &merged]);
    trace
}
