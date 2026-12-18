//! A disclosed three-way preview must judge the same visible retirements as landing.
use super::super::super::super::fixture::{OWNER, SCOPE};
use super::*;
use worth_query_host::{BranchId, MergeReview, Resolutions, ScopeKey, Session, MAIN};

/// The fork removes a linked leaf while its backup covers the old region.
/// Main moves the backup away while the leaf still stands. Both branches
/// also edit distinct visible rows so the absent twin takes the same path.
fn diverge(editor: &Session<Checked>, scope: Option<ScopeKey>, retire_root: bool) -> BranchId {
    let who = editor.principal();
    let ((book, marker, linked), _) = editor
        .act::<Change, _>(Run::Fresh, who, None, |d| {
            let book = d.insert(Book { label: 1 })?;
            let marker = d.insert_owned(book, entry(20))?;
            let linked = if let Some(scope) = scope {
                let other = d.in_scope(scope).insert(Book { label: 2 })?;
                let root = d.insert_owned(other, entry(1))?;
                let leaf = d.insert_owned(other, entry(7))?;
                let mut replacement = entry(9);
                replacement.area = area(7);
                let backup = d.insert_owned(other, replacement)?;
                d.relate::<Link>(root, leaf)?;
                Some((root, leaf, backup))
            } else {
                None
            };
            Ok((book, marker, linked))
        })
        .and_then(Acted::executed)
        .unwrap();
    let branches = editor.branches();
    let fork = branches.create("feat").unwrap();
    branches.switch(fork).unwrap();
    editor
        .act::<Change, _>(Run::Fresh, who, None, |d| {
            if let Some((root, leaf, _)) = linked {
                d.delete(leaf)?;
                if retire_root {
                    d.delete(root)?;
                }
            }
            d.set(marker, Entry::END, 40)
        })
        .and_then(Acted::executed)
        .unwrap();
    branches.switch(MAIN).unwrap();
    editor
        .act::<Change, _>(Run::Fresh, who, None, |d| {
            if let Some((_, _, backup)) = linked {
                d.set(backup, Entry::AREA, area(99))?;
            }
            d.set(book, Book::LABEL, 3)
        })
        .and_then(Acted::executed)
        .unwrap();
    fork
}

fn missing_replacement<T>(answer: Result<T, Error>) {
    match answer {
        Err(Error::Invariant {
            rule: "records.retirement",
            message,
        }) => assert_eq!(&*message, "missing replacement"),
        Err(error) => panic!("unexpected refusal {error:?}"),
        Ok(_) => panic!("accepted a linked deletion with no replacement"),
    }
}

fn check_retirement(retire_root: bool) {
    let home = checked(&RamDisk::new(), |_| Ok(()));
    let editor = home.session(principal(&home, "writer", OWNER)).unwrap();
    let fork = diverge(&editor, Some(SCOPE), retire_root);
    let branches = editor.branches();
    let choices = Resolutions::new();
    let before = editor.pin().unwrap().commit();
    let preview = branches.preview_merge(fork, &choices);
    missing_replacement(branches.merge_branch(fork, &choices, None, None));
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

fn limited_review(scope: Option<ScopeKey>) -> MergeReview {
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
    let choices = Resolutions::new();
    subjects.lock().unwrap().clear();
    let review = home
        .session(reviewer)
        .unwrap()
        .branches()
        .preview_merge(fork, &choices)
        .unwrap();
    assert_eq!(
        *subjects.lock().unwrap(),
        [review.landed().unwrap()[0].entity]
    );
    if scope.is_some() {
        missing_replacement(editor.branches().preview_merge(fork, &choices));
    }
    review
}

#[test]
fn hidden_retirements_are_absent_from_the_disclosed_review() {
    let absent = limited_review(None);
    let hidden = limited_review(Some(EDITED_ELSEWHERE[0]));
    assert!(!absent.fast_forward() && !absent.up_to_date());
    assert_eq!(absent.landed().unwrap().len(), 1);
    // The digest binds the actual heads. Compare every disclosed decision and change.
    assert_eq!(hidden.conflicts(), absent.conflicts());
    assert_eq!(hidden.field_conflicts(), absent.field_conflicts());
    assert_eq!(hidden.fast_forward(), absent.fast_forward());
    assert_eq!(hidden.up_to_date(), absent.up_to_date());
    assert_eq!(hidden.landed(), absent.landed());
    assert_eq!(hidden.landed_values(), absent.landed_values());
    assert_eq!(hidden.landed_edges(), absent.landed_edges());
    assert_eq!(hidden.readiness(), absent.readiness());
}
