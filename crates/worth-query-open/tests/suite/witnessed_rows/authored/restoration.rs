use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::{OpsReadExt, OpsSessionExt};

fn retired_on_source(new_part: bool) -> (World, Session<Yard>, BranchId, EntityRef<Chunk>) {
    let w = apart(false, &OWNERS[..2]);
    let supplier = user(&w, "supplier", &[], EDITOR);
    let designer = user(&w, "designer", EDITOR, VIEWER);
    // Start the feature at a retirement so the base lacks both rows.
    let existing = (!new_part).then(|| {
        let row = publish(&w, &designer, 7).unwrap();
        edit_ops(&supplier, vec![YardOp::DeletePart { part: w.parts[1] }]);
        row
    });
    let source = branch(&w);
    for (label, session) in [("supplier", &supplier), ("designer", &designer)] {
        grant(
            &w.home,
            (&format!("{label} source"), session.principal()),
            OWNER,
            GrantTarget::Branch(source),
        );
        session.branches().switch(source).unwrap();
    }
    let subject = w.parts[0];
    let (part, row) = if let Some(row) = existing {
        supplier
            .branches()
            .revert_commit(supplier.pin().unwrap().commit())
            .unwrap();
        designer
            .act(Run::fresh(EditAs {
                subject,
                ops: worth_query_decl::BoundedVec::new(vec![YardOp::SetChunkGap {
                    chunk: row,
                    gap: 21,
                }])
                .unwrap(),
            }))
            .unwrap();
        (w.parts[1], row)
    } else {
        let part = edit_ops(
            &supplier,
            vec![YardOp::InsertPart {
                scope: OWNERS[1].get(),
                gap: 9,
                spot: None,
                against: None,
            }],
        )
        .parts[0];
        let row = designer
            .act(Run::fresh(EditAs {
                subject,
                ops: worth_query_decl::BoundedVec::new(vec![YardOp::InsertWitnessedChunk {
                    key: worth_query_decl::InlineBytes::new(b"new").unwrap(),
                    gap: 21,
                    witnesses: vec![part.id()],
                }])
                .unwrap(),
            }))
            .and_then(Acted::executed)
            .unwrap()
            .0
            .chunks[0];
        (part, row)
    };
    assert_eq!(
        w.author.pin().unwrap().get_row(row).unwrap().unwrap().gap,
        21
    );
    edit_ops(&supplier, vec![YardOp::DeletePart { part }]);
    assert!(!w.author.pin().unwrap().exists(row).unwrap());
    (w, supplier, source, row)
}

fn refused(new_part: bool, pick: bool, diverge: bool) {
    let (w, supplier, source, row) = retired_on_source(new_part);
    supplier
        .branches()
        .revert_commit(supplier.pin().unwrap().commit())
        .unwrap();
    assert_eq!(
        w.author.pin().unwrap().get_row(row).unwrap().unwrap().gap,
        21
    );
    let restored = supplier.pin().unwrap().commit();
    w.author.branches().switch(MAIN).unwrap();
    if diverge {
        edit_ops(
            &w.author,
            vec![YardOp::SetGap {
                part: w.parts[2],
                gap: 18,
            }],
        );
    }
    let branches = supplier.branches();
    branches.switch(MAIN).unwrap();
    let before = w.author.pin().unwrap().commit();
    let result = if pick {
        branches.cherry_pick(restored).map(|_| ())
    } else {
        branches.merge_branch(source, None, None).map(|_| ())
    };
    assert!(
        matches!(result, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{result:?}"
    );
    assert_eq!(w.author.pin().unwrap().commit(), before);
    assert!(!w.author.pin().unwrap().exists(row).unwrap());
}

#[test]
fn restoring_a_witness_cannot_land_an_edit_without_subject_authority() {
    for diverge in [false, true] {
        refused(false, false, diverge);
    }
}

#[test]
fn restoring_a_new_witness_cannot_land_a_new_dependent_without_subject_authority() {
    refused(true, false, true);
}

#[test]
fn picking_a_restoration_cannot_import_an_edit_without_subject_authority() {
    refused(false, true, false);
}

#[test]
fn picking_the_targets_own_retired_row_restores_its_blob() {
    let w = apart(false, &OWNERS[..2]);
    let supplier = user(&w, "supplier", &[], EDITOR);
    let row = publish(&w, &w.author, 7).unwrap();
    edit_ops(&supplier, vec![YardOp::DeletePart { part: w.parts[1] }]);
    let source = branch(&w);
    grant(
        &w.home,
        ("supplier source", supplier.principal()),
        OWNER,
        GrantTarget::Branch(source),
    );
    let branches = supplier.branches();
    branches.switch(source).unwrap();
    branches
        .revert_commit(supplier.pin().unwrap().commit())
        .unwrap();
    let restored = supplier.pin().unwrap().commit();
    branches.switch(MAIN).unwrap();
    branches.cherry_pick(restored).unwrap();
    assert_eq!(bytes(&w.pin(), row).unwrap(), 7u64.to_le_bytes());
}

enum Return {
    Revert,
    Merge,
    Pick,
    Undo,
}

fn after_landing(insert: bool, route: Return) {
    let w = apart(false, &OWNERS[..2]);
    let supplier = user(&w, "supplier", &[], EDITOR);
    let designer = user(&w, "designer", EDITOR, VIEWER);
    let original = (!insert).then(|| publish(&w, &designer, 7).unwrap());
    let source = branch(&w);
    for (label, session) in [("supplier", &supplier), ("designer", &designer)] {
        grant(
            &w.home,
            (&format!("{label} source"), session.principal()),
            OWNER,
            GrantTarget::Branch(source),
        );
        session.branches().switch(source).unwrap();
    }
    let row = if let Some(row) = original {
        designer
            .act(Run::fresh(EditAs {
                subject: w.parts[0],
                ops: worth_query_decl::BoundedVec::new(vec![YardOp::SetChunkGap {
                    chunk: row,
                    gap: 21,
                }])
                .unwrap(),
            }))
            .unwrap();
        row
    } else {
        publish(&w, &designer, 21).unwrap()
    };
    assert_eq!(
        w.author.pin().unwrap().get_row(row).unwrap().unwrap().gap,
        21
    );
    edit_ops(&supplier, vec![YardOp::DeletePart { part: w.parts[1] }]);
    let deletion = supplier.pin().unwrap().commit();
    let branches = supplier.branches();
    w.author.branches().switch(MAIN).unwrap();
    branches.switch(MAIN).unwrap();
    let previous = supplier.pin().unwrap().commit();
    branches.merge_branch(source, None, None).unwrap();
    let landed = supplier.pin().unwrap().commit();
    assert!(!w.pin().exists(row).unwrap());
    let result = match route {
        Return::Undo => {
            w.author
                .history()
                .undo(&w.author.branch_head().unwrap())
                .unwrap();
            assert_eq!(w.pin().commit(), previous);
            assert_eq!(
                w.pin().get_row(row).unwrap().map(|chunk| chunk.gap),
                original.map(|_| 7)
            );
            return;
        }
        Return::Revert => branches.revert_commit(deletion).map(|_| ()),
        Return::Merge | Return::Pick => {
            branches.switch(source).unwrap();
            branches.revert_commit(deletion).unwrap();
            let restored = supplier.pin().unwrap().commit();
            branches.switch(MAIN).unwrap();
            if matches!(route, Return::Pick) {
                branches.cherry_pick(restored).map(|_| ())
            } else {
                branches.merge_branch(source, None, None).map(|_| ())
            }
        }
    };
    assert!(
        matches!(result, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{result:?}"
    );
    assert_eq!(w.pin().commit(), landed);
    assert!(!w.pin().exists(row).unwrap());
}

#[test]
fn revert_after_landing_a_deletion_cannot_import_a_feature_edit() {
    after_landing(false, Return::Revert);
}

#[test]
fn revert_after_landing_a_deletion_cannot_import_a_feature_insertion() {
    after_landing(true, Return::Revert);
}

#[test]
fn merge_after_landing_a_deletion_cannot_import_a_feature_edit() {
    after_landing(false, Return::Merge);
}

#[test]
fn merge_after_landing_a_deletion_cannot_import_a_feature_insertion() {
    after_landing(true, Return::Merge);
}

#[test]
fn pick_after_landing_a_deletion_cannot_import_a_feature_edit() {
    after_landing(false, Return::Pick);
}

#[test]
fn pick_after_landing_a_deletion_cannot_import_a_feature_insertion() {
    after_landing(true, Return::Pick);
}

#[test]
fn undo_after_landing_a_deletion_cannot_import_a_feature_edit() {
    after_landing(false, Return::Undo);
}

#[test]
fn undo_after_landing_a_deletion_cannot_import_a_feature_insertion() {
    after_landing(true, Return::Undo);
}

#[test]
fn reverting_the_targets_own_deletion_restores_its_original_row() {
    let w = apart(false, &OWNERS[..2]);
    let supplier = user(&w, "supplier", &[], EDITOR);
    let row = publish(&w, &w.author, 7).unwrap();
    edit_ops(&supplier, vec![YardOp::DeletePart { part: w.parts[1] }]);
    assert!(!w.pin().exists(row).unwrap());
    supplier
        .branches()
        .revert_commit(supplier.pin().unwrap().commit())
        .unwrap();
    assert_eq!(w.pin().get_row(row).unwrap().unwrap().gap, 7);
    assert_eq!(bytes(&w.pin(), row).unwrap(), 7u64.to_le_bytes());
}

fn merge_retired(new_part: bool, undo: bool) {
    let (w, supplier, source, row) = retired_on_source(new_part);
    let deletion = supplier.pin().unwrap().commit();
    let branches = supplier.branches();
    branches.switch(MAIN).unwrap();
    w.author.branches().switch(MAIN).unwrap();
    let before = w.pin();
    branches.merge_branch(source, None, None).unwrap();
    let landed = w.pin();
    assert!(landed.diff_from(&before).unwrap().is_empty());
    assert!(!landed.exists(row).unwrap());
    let merge = w.author.commit_info(landed.commit()).unwrap().unwrap();
    if undo {
        w.author
            .history()
            .undo(&w.author.branch_head().unwrap())
            .unwrap();
        assert!(!w.pin().exists(row).unwrap());
        assert_eq!(w.pin().commit(), before.commit());
    } else {
        let result = branches.revert_commit(deletion);
        assert!(!w.pin().exists(row).unwrap());
        assert!(
            matches!(result, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
            "{result:?}"
        );
        assert_eq!(w.pin().commit(), landed.commit());
    }
    assert_eq!(merge.parents(), &[before.commit(), deletion]);
}

#[test]
fn revert_cannot_import_a_dependent_of_a_branch_only_witness() {
    merge_retired(true, false);
}

#[test]
fn undo_cannot_import_a_dependent_of_a_branch_only_witness() {
    merge_retired(true, true);
}

#[test]
fn revert_cannot_import_an_edit_between_two_retirements() {
    merge_retired(false, false);
}

#[test]
fn undo_cannot_import_an_edit_between_two_retirements() {
    merge_retired(false, true);
}
