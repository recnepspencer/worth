//! A disclosed three-way preview must judge the same visible retirements as landing.
use super::super::super::super::fixture::{OWNER, SCOPE};
use super::*;
use worth_query_decl::ScopeKey;
use worth_query_host::{BranchId, ConflictReview, Session, MAIN};
use worth_query_ops::OpsConflictReviewExt;

/// The fork removes a linked leaf while its backup covers the old region.
/// Main moves the backup away while the leaf still stands. Both branches
/// also edit distinct visible rows so the absent twin takes the same path.
fn diverge(editor: &Session<Checked>, scope: Option<ScopeKey>, retire_root: bool) -> BranchId {
    let mut ops = vec![
        RecordOp::InsertBook { label: 1 },
        entry_on_last_op(entry(20)),
    ];
    if let Some(scope) = scope {
        ops.push(RecordOp::InScope { scope });
        ops.push(RecordOp::InsertBook { label: 2 });
        ops.push(entry_on_last_op(entry(1)));
        ops.push(entry_on_last_op(entry(7)));
        let mut replacement = entry(9);
        replacement.area = area(7);
        ops.push(entry_on_last_op(replacement));
        ops.push(RecordOp::RelateEntriesByIdx {
            from_idx: 1,
            to_idx: 2,
        });
    }
    let (seeded, _) = editor
        .act(Run::fresh(Change::ops(ops)))
        .and_then(Acted::executed)
        .unwrap();
    let (book, marker) = (seeded.books[0], seeded.entries[0]);
    let linked = if scope.is_some() {
        Some((seeded.entries[1], seeded.entries[2], seeded.entries[3]))
    } else {
        None
    };
    let branches = editor.branches();
    let fork = branches.create("feat").unwrap();
    branches.switch(fork).unwrap();
    let mut fork_ops = Vec::new();
    if let Some((root, leaf, _)) = linked {
        fork_ops.push(RecordOp::DeleteEntry { entry: leaf });
        if retire_root {
            fork_ops.push(RecordOp::DeleteEntry { entry: root });
        }
    }
    fork_ops.push(RecordOp::SetEntryEnd {
        entry: marker,
        end: 40,
    });
    editor
        .act(Run::fresh(Change::ops(fork_ops)))
        .and_then(Acted::executed)
        .unwrap();
    branches.switch(MAIN).unwrap();
    let mut main_ops = Vec::new();
    if let Some((_, _, backup)) = linked {
        main_ops.push(RecordOp::SetEntryArea {
            entry: backup,
            area: area(99),
        });
    }
    main_ops.push(RecordOp::SetBookLabel { book, label: 3 });
    editor
        .act(Run::fresh(Change::ops(main_ops)))
        .and_then(Acted::executed)
        .unwrap();
    fork
}

fn missing_replacement<T>(answer: Result<T, Error>) {
    match answer {
        Err(ref e)
            if e.invariant()
                .is_some_and(|v| v.rule() == "records.retirement") =>
        {
            assert_eq!(e.invariant().unwrap().message(), "missing replacement")
        }
        Err(error) => panic!("unexpected refusal {error:?}"),
        Ok(_) => panic!("accepted a linked deletion with no replacement"),
    }
}

fn check_retirement(retire_root: bool) {
    let home = checked(&RamDisk::new(), |_| Ok(()));
    let editor = home.session(principal(&home, "writer", OWNER)).unwrap();
    let fork = diverge(&editor, Some(SCOPE), retire_root);
    let branches = editor.branches();
    let before = editor.pin().unwrap().commit();
    let preview = branches.review(worth_query_host::ReviewTarget::Merge(fork));
    missing_replacement(branches.merge_branch(fork, None, None));
    assert_eq!(before, editor.pin().unwrap().commit());
    missing_replacement(preview);
}

#[test]
fn review_and_landing_refuse_the_same_uncovered_deletion() {
    check_retirement(false);
}

#[test]
fn a_deleted_source_still_counts_as_a_prior_endpoint_in_review() {
    check_retirement(true);
}

fn limited_review(
    scope: Option<ScopeKey>,
) -> (
    ConflictReview<Checked>,
    Vec<worth_query_host::RowChange>,
    Vec<worth_query_host::EdgeChange>,
) {
    use worth_query_ops::OpsReadExt;
    let subjects = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&subjects);
    let home = checked(&RamDisk::new(), move |rows| {
        for row in rows.iter() {
            seen.lock().unwrap().push(row.id().id());
        }
        Ok(())
    });
    let writer = principal(&home, "writer", OWNER);
    let reviewer = principal(&home, "reviewer", OWNER);
    grant(
        &home,
        ("other", writer),
        EDITOR,
        GrantTarget::Scope(EDITED_ELSEWHERE[0]),
    );
    let editor = home.session(writer).unwrap();
    let fork = diverge(&editor, scope, true);
    subjects.lock().unwrap().clear();
    let reviewer_session = home.session(reviewer).unwrap();
    let before = reviewer_session.pin().unwrap();
    let review = reviewer_session
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    let seen = std::mem::take(&mut *subjects.lock().unwrap());
    let (rows, edges) = review
        .with_candidate(|p| Ok((p.diff_from(&before)?, p.edge_diff_from(&before)?)))
        .unwrap();
    assert_eq!(seen, [rows[0].entity]);
    if scope.is_some() {
        missing_replacement(
            editor
                .branches()
                .review(worth_query_host::ReviewTarget::Merge(fork)),
        );
    }
    (review, rows, edges)
}

#[test]
fn hidden_retirements_are_absent_from_the_disclosed_review() {
    let (absent, absent_rows, absent_edges) = limited_review(None);
    let (hidden, hidden_rows, hidden_edges) = limited_review(Some(EDITED_ELSEWHERE[0]));
    assert!(!absent.fast_forward() && !absent.up_to_date());
    assert_eq!(absent_rows.len(), 1);
    // The digest binds the actual heads. Compare every disclosed decision and change.
    assert_eq!(hidden.conflicts(), absent.conflicts());
    assert_eq!(hidden.fast_forward(), absent.fast_forward());
    assert_eq!(hidden.up_to_date(), absent.up_to_date());
    assert_eq!(hidden_rows, absent_rows);
    assert_eq!(hidden_edges, absent_edges);
    assert_eq!(
        hidden.readiness().unwrap().is_ready(),
        absent.readiness().unwrap().is_ready()
    );
}
