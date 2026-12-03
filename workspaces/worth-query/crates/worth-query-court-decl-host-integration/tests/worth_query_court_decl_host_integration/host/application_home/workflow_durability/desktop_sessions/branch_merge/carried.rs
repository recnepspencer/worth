//! What one side ran, the merge brings whole.
use super::*;

#[test]
fn an_enrolled_document_merges_with_its_whole_workflow() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        let enrolled = lane.enroll(eco, 4100);
        lane.propose(&enrolled, 4110);
        lane.assess(&enrolled, 4120);
        let ran = lane.frontier(eco, &enrolled.original);

        let merged = lane.merged(lane.main(), eco);
        assert_eq!(
            workflow_changes(merged.changes()),
            [("reviewed-document".to_owned(), WorkflowChange::Enrolled)]
        );
        let lane = lane.reopened();
        let main = lane.frontier(lane.main(), &enrolled.original);
        assert_eq!(project(&main), project(&ran), "the exact stage");
        assert_eq!(main.state, WorthQueryWorkflowObservedState::Ready);

        // The merged instance runs on the target.
        let there = lane.running_on(lane.main(), &enrolled);
        lane.assess(&there, 4140);
        lane.completes(&there, 4150);
        lane.close();
    });
}

#[test]
fn a_later_stage_of_a_merged_document_merges_after_it() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        let enrolled = lane.enroll(eco, 4200);
        lane.merged(lane.main(), eco);

        lane.propose(&enrolled, 4210);
        let ran = lane.frontier(eco, &enrolled.original);
        let merged = lane.merged(lane.main(), eco);
        assert_eq!(
            workflow_changes(merged.changes()),
            [("reviewed-document".to_owned(), WorkflowChange::Progressed)]
        );
        let lane = lane.reopened();
        let main = lane.frontier(lane.main(), &enrolled.original);
        assert_eq!(project(&main), project(&ran));
        assert!(matches!(main.standing, Standing::Live(_)));
        lane.close();
    });
}

/// A fork copies history, not execution: the copy of an instance that runs on
/// `main` stays a copy, however far `main` runs it.
#[test]
fn a_stage_run_on_main_reaches_a_branch_as_history() {
    on_each_medium(|lane| {
        let enrolled = lane.enroll(lane.main(), 4400);
        let eco = lane.cut("eco/rev-b");
        lane.propose(&enrolled, 4410);
        let ran = lane.frontier(lane.main(), &enrolled.original);
        lane.merged(eco, lane.main());

        let lane = lane.reopened();
        let eco = lane.branch("eco/rev-b");
        let copy = lane.frontier(eco, &enrolled.original);
        assert_eq!(project(&copy), project(&ran));
        assert_eq!(
            copy.standing,
            Standing::Historical(WorthQueryWorkflowHistoricalPosture::Fork)
        );
        lane.close();
    });
}

#[test]
fn a_copy_continued_on_a_branch_merges_as_the_one_that_runs() {
    on_each_medium(|lane| {
        let enrolled = lane.enroll(lane.main(), 4700);
        let eco = lane.cut("eco/rev-b");
        let continued = lane.continue_copy(eco, &enrolled, 4701);
        lane.propose(&continued, 4710);
        lane.merged(lane.main(), eco);

        let lane = lane.reopened();
        let ended = lane.frontier(lane.main(), &enrolled.original);
        assert_eq!(ended.state, WorthQueryWorkflowObservedState::Migrated);
        lane.assess(&lane.running_on(lane.main(), &continued), 4720);
        lane.close();
    });
}

#[test]
fn a_workflow_only_merge_reports_impact_on_reads_of_its_subject() {
    use document::record_history::query::Input as ReadDocument;
    use worth_query_host::facade::branches::MergeImpactQuery;

    on_each_medium(|lane| {
        let main = lane.main();
        let side = lane.cut("workflow-only");
        lane.enroll(side, 4160);
        lane.on(main, |session| {
            let branches = session.branches();
            let PreviewOutcome::Preview(preview) = branches.preview_merge(main, side).unwrap()
            else {
                panic!("the source has new workflow history");
            };
            assert!(matches!(
                preview.changes(),
                [SemanticChange::Workflow { .. }]
            ));
            let impact = branches
                .preview_merge_impact(
                    None,
                    &RefSpec::Head(main),
                    &RefSpec::Head(side),
                    &[MergeImpactQuery::of::<ReadDocument>()],
                )
                .unwrap();
            assert!(!impact.scope_filtered());
            let [read] = impact.impacted() else {
                panic!("expected the workflow subject to be affected: {impact:?}");
            };
            assert_eq!(read.changes(), [0]);
            let medium = if lane.home.is_directory() {
                "directory"
            } else {
                "memory"
            };
            let scope = worth_query_host::facade::branches::DisclosureScope::new();
            let queries = [MergeImpactQuery::of::<ReadDocument>()];
            seeded_impact_trace(
                &format!("workflow_{medium}"),
                "Workflow",
                |changed, whole| {
                    let from = if changed { side } else { main };
                    let impact = branches
                        .preview_merge_impact(
                            (!whole).then_some(&scope),
                            &RefSpec::Head(main),
                            &RefSpec::Head(from),
                            &queries,
                        )
                        .unwrap();
                    assert_eq!(impact.scope_filtered(), !whole);
                    !impact.impacted().is_empty()
                },
            );
        });
        lane.close();
    });
}

#[path = "../../../../../../../../../../../specs/quint/merge_impact/trace_rows.rs"]
mod trace_rows;
use trace_rows::seeded_impact_trace;
