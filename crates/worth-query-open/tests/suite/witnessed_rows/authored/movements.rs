use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsRefTransactionExt;
use worth_query_ops::{OpsConflictReviewExt, OpsReadExt, OpsSessionExt};
use worth_query_ops::{SignedMergePreparation, SignedMergeStatus};

#[derive(Clone, Copy)]
enum Movement {
    FastForward,
    Merge,
    Pick,
    Revert,
    MergeEdited,
    PickEdited,
    MergeRestore,
    ForwardRestore,
    EditedRestore,
}

fn supplier_view(hidden: bool, movement: Movement) -> (bool, usize, Vec<RowChange>) {
    let w = apart(false, &OWNERS[..2]);
    let supplier = user(&w, "supplier", &[], EDITOR);
    let designer = user(&w, "designer", EDITOR, VIEWER);
    let id = hidden.then(|| publish(&w, &designer, 7).unwrap());
    let part = w.parts[1];
    let restore = matches!(
        movement,
        Movement::MergeRestore | Movement::ForwardRestore | Movement::EditedRestore
    );
    if restore {
        edit_ops(&supplier, vec![YardOp::DeletePart { part }]);
    }
    let source = branch(&w);
    grant(
        &w.home,
        ("supplier source", supplier.principal()),
        OWNER,
        GrantTarget::Branch(source),
    );
    supplier.branches().switch(source).unwrap();
    if restore {
        supplier
            .branches()
            .revert_commit(supplier.pin().unwrap().commit())
            .unwrap();
    } else {
        edit_ops(&supplier, vec![YardOp::DeletePart { part }]);
    }
    if matches!(movement, Movement::EditedRestore) {
        let row = id.unwrap();
        w.author
            .act(Run::fresh(EditAs {
                subject: w.parts[0],
                ops: worth_query_decl::BoundedVec::new(vec![YardOp::SetChunkGap {
                    chunk: row,
                    gap: 21,
                }])
                .unwrap(),
            }))
            .unwrap();
    }
    let deletion = supplier.pin().unwrap().commit();
    w.author.branches().switch(MAIN).unwrap();
    if matches!(
        movement,
        Movement::Merge | Movement::MergeEdited | Movement::MergeRestore
    ) {
        edit_ops(
            &w.author,
            vec![YardOp::SetGap {
                part: w.parts[2],
                gap: 18,
            }],
        );
    }
    if matches!(movement, Movement::MergeEdited | Movement::PickEdited)
        && let Some(row) = id
    {
        designer
            .act(Run::fresh(EditAs {
                subject: w.parts[0],
                ops: worth_query_decl::BoundedVec::new(vec![YardOp::SetChunkGap {
                    chunk: row,
                    gap: 12,
                }])
                .unwrap(),
            }))
            .unwrap();
    }
    let reverting = matches!(movement, Movement::Revert);
    if !reverting {
        supplier.branches().switch(MAIN).unwrap();
    }
    let before = supplier.pin().unwrap();
    let branches = supplier.branches();
    match movement {
        Movement::FastForward
        | Movement::Merge
        | Movement::MergeEdited
        | Movement::MergeRestore
        | Movement::ForwardRestore => {
            let shown = branches
                .review(worth_query_host::ReviewTarget::Merge(source))
                .unwrap();
            assert!(shown.conflicts().is_empty());
            assert!(!shown.fast_forward());
            branches.merge_branch(source, None, None).unwrap();
            assert_ne!(supplier.pin().unwrap().commit(), deletion);
        }
        Movement::EditedRestore => {
            assert!(matches!(
                branches.merge_branch(source, None, None),
                Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized));
            assert_eq!(supplier.pin().unwrap().commit(), before.commit());
        }
        Movement::Pick | Movement::PickEdited => {
            branches.cherry_pick(deletion).unwrap();
        }
        Movement::Revert => {
            branches.revert_commit(deletion).unwrap();
        }
    }
    let restored = reverting || (restore && !matches!(movement, Movement::EditedRestore));
    let pin = supplier.pin().unwrap();
    assert_eq!(pin.exists(part).unwrap(), restored);
    if let Some(id) = id {
        assert!(!pin.exists(id).unwrap());
        assert!(
            matches!(bytes(&pin, id), Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound)
        );
        if reverting {
            w.author.branches().switch(source).unwrap();
        }
        let joint = w.author.pin().unwrap();
        assert_eq!(joint.exists(id).unwrap(), restored);
        if restored {
            assert_eq!(bytes(&joint, id).unwrap(), 7u64.to_le_bytes());
        }
    }
    (
        pin.exists(part).unwrap(),
        pin.query(Chunks).unwrap().rows().len(),
        pin.diff_from(&before).unwrap(),
    )
}

#[test]
fn keeping_a_witness_keeps_the_edited_dependent_on_either_side() {
    use worth_query_host::Side;
    for keep in [Side::Target, Side::Source] {
        let w = apart(false, &OWNERS[..2]);
        let row = publish(&w, &w.author, 7).unwrap();
        let source = branch(&w);
        let branches = w.author.branches();
        let (deleted, edited) = if keep == Side::Target {
            (source, MAIN)
        } else {
            (MAIN, source)
        };
        branches.switch(deleted).unwrap();
        edit_ops(&w.author, vec![YardOp::DeletePart { part: w.parts[1] }]);
        branches.switch(edited).unwrap();
        edit_ops(
            &w.author,
            vec![YardOp::SetGap {
                part: w.parts[1],
                gap: 17,
            }],
        );
        w.author
            .act(Run::fresh(EditAs {
                subject: w.parts[0],
                ops: worth_query_decl::BoundedVec::new(vec![YardOp::SetChunkGap {
                    chunk: row,
                    gap: 12,
                }])
                .unwrap(),
            }))
            .unwrap();
        branches.switch(MAIN).unwrap();
        let review = branches
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap();
        assert_eq!(
            review
                .conflicts()
                .iter()
                .filter(|c| matches!(c, worth_query_host::Conflict::Delete { .. }))
                .count(),
            1
        );
        let mut choices = review.clone_merge().unwrap();
        choices
            .resolve(
                review
                    .conflicts()
                    .iter()
                    .find(|c| matches!(c, worth_query_host::Conflict::Delete { .. }))
                    .unwrap(),
                keep,
            )
            .unwrap();
        let shown = {
            let mut _r = choices.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        };
        assert!(shown.conflicts().is_empty());
        branches
            .ref_transaction()
            .unwrap()
            .land(choices.clone_merge().unwrap(), None)
            .unwrap();
        assert_eq!(w.pin().get_row(row).unwrap().unwrap().gap, 12);
        assert_eq!(bytes(&w.pin(), row).unwrap(), 7u64.to_le_bytes());
    }
}

#[test]
fn an_authored_edit_after_restoration_still_requires_subject_authority() {
    supplier_view(true, Movement::EditedRestore);
}

#[test]
fn merging_a_revert_onto_an_unchanged_target_restores_hidden_dependents() {
    assert_eq!(
        supplier_view(false, Movement::ForwardRestore),
        supplier_view(true, Movement::ForwardRestore)
    );
}

#[test]
fn merging_a_revert_restores_hidden_dependents() {
    assert_eq!(
        supplier_view(false, Movement::MergeRestore),
        supplier_view(true, Movement::MergeRestore)
    );
}

#[test]
fn picking_a_deletion_retires_hidden_target_edits() {
    assert_eq!(
        supplier_view(false, Movement::PickEdited),
        supplier_view(true, Movement::PickEdited)
    );
}

#[test]
fn merging_a_deletion_retires_hidden_target_edits() {
    assert_eq!(
        supplier_view(false, Movement::MergeEdited),
        supplier_view(true, Movement::MergeEdited)
    );
}

#[test]
fn merging_a_supplier_deletion_discloses_no_hidden_dependents() {
    for movement in [Movement::FastForward, Movement::Merge] {
        assert_eq!(
            supplier_view(false, movement),
            supplier_view(true, movement)
        );
    }
}

#[test]
fn picking_a_supplier_deletion_discloses_no_hidden_dependents() {
    assert_eq!(
        supplier_view(false, Movement::Pick),
        supplier_view(true, Movement::Pick)
    );
}

#[test]
fn reverting_a_supplier_deletion_restores_hidden_dependents_silently() {
    assert_eq!(
        supplier_view(false, Movement::Revert),
        supplier_view(true, Movement::Revert)
    );
}

#[test]
fn adopting_gestures_preserves_the_subject_of_inserted_edited_and_deleted_rows() {
    let w = apart(false, &OWNERS[..2]);
    let designer = user(&w, "designer", EDITOR, VIEWER);
    let subject = w.parts[0];
    let mut upload = designer.upload_blob().unwrap();
    upload.push(b"draft").unwrap();
    let ticket = upload.commit().unwrap();
    let blob = worth_query_decl::InlineBytes::new(
        worth_query_decl::lowering::encode_column(&ticket)
            .unwrap()
            .into_vec(),
    )
    .unwrap();
    let gesture = designer.begin_gesture().unwrap();
    let row = gesture
        .act(Run::fresh(EditAs {
            subject,
            ops: worth_query_decl::BoundedVec::new(vec![YardOp::InsertWitnessedChunkWithBlob {
                key: worth_query_decl::InlineBytes::new(b"draft").unwrap(),
                gap: 7,
                witnesses: vec![w.parts[1].id()],
                blob,
            }])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .chunks[0];
    gesture.adopt(None).unwrap();
    assert_eq!(bytes(&w.pin(), row).unwrap(), b"draft");
    let gesture = designer.begin_gesture().unwrap();
    gesture
        .act(Run::fresh(EditAs {
            subject,
            ops: worth_query_decl::BoundedVec::new(vec![YardOp::SetChunkGap {
                chunk: row,
                gap: 12,
            }])
            .unwrap(),
        }))
        .unwrap();
    gesture.adopt(None).unwrap();
    assert_eq!(w.pin().get_row(row).unwrap().unwrap().gap, 12);
    let gesture = designer.begin_gesture().unwrap();
    gesture
        .act(Run::fresh(EditAs {
            subject,
            ops: worth_query_decl::BoundedVec::new(vec![YardOp::DeleteChunk { chunk: row }])
                .unwrap(),
        }))
        .unwrap();
    gesture.adopt(None).unwrap();
    assert!(!w.pin().exists(row).unwrap());
}

fn signed(insert: bool, lost: bool) {
    let w = apart(false, &OWNERS);
    let source = branch(&w);
    let reviewer = entrant(&w.home, "reviewer");
    for (label, branch) in [("review source", source), ("review main", MAIN)] {
        grant(
            &w.home,
            (label, reviewer),
            &[OWNER, &[Ability::Approve]].concat(),
            GrantTarget::Branch(branch),
        );
    }
    grant(
        &w.home,
        ("signer default", w.author.principal()),
        VIEWER,
        GrantTarget::Scope(ScopeKey::DEFAULT),
    );
    for scope in OWNERS.into_iter().chain([APART, DENIED, ScopeKey::DEFAULT]) {
        grant(
            &w.home,
            (&format!("review {}", scope.get()), reviewer),
            &[Ability::Read, Ability::Approve],
            GrantTarget::Scope(scope),
        );
    }
    let reviewer = w.home.session(reviewer).unwrap();
    let row = if insert {
        edit_ops(
            &w.author,
            vec![YardOp::SetGap {
                part: w.parts[0],
                gap: 10,
            }],
        );
        None
    } else {
        Some(publish(&w, &w.author, 7).unwrap())
    };
    w.author.branches().switch(MAIN).unwrap();
    if lost {
        edit_ops(&w.author, vec![YardOp::DeletePart { part: w.parts[1] }]);
    }
    let refs = w.author.branches().ref_transaction().unwrap();
    let shown = refs.review(source).unwrap();
    let mut sign_ops = Vec::new();
    if insert {
        sign_ops.push(YardOp::InsertWitnessedChunk {
            key: worth_query_decl::InlineBytes::new(b"signed").unwrap(),
            gap: 7,
            witnesses: vec![w.parts[1].id()],
        });
    }
    sign_ops.push(YardOp::SetGap {
        part: w.parts[2],
        gap: 22,
    });
    let plan = refs
        .plan_signed_merge(
            &shown,
            [9; 32],
            Sign {
                subject: w.parts[2],
                ops: worth_query_decl::BoundedVec::new(sign_ops).unwrap(),
            },
        )
        .unwrap();
    reviewer.branches().approve(plan.proposal()).unwrap();
    let (_, (inspected_row, visible)) = w
        .author
        .inspect_signed_merge(&plan, |_, pin| {
            let found = match row {
                Some(r) => Some(r),
                None => pin
                    .query(Chunks)?
                    .rows()
                    .first()
                    .map(|r| r.id())
                    .transpose()?,
            };
            let vis = match found {
                Some(r) => pin.exists(r)?,
                None => false,
            };
            Ok((found, vis))
        })
        .unwrap();
    assert_eq!(visible, !lost);
    let SignedMergePreparation::Staged(stage, visible) = w
        .author
        .prepare_signed_merge(&plan, None, |pin| match inspected_row {
            Some(r) => pin.exists(r),
            None => Ok(false),
        })
        .unwrap()
    else {
        panic!("missing stage")
    };
    assert_eq!(visible, !lost);
    assert!(matches!(
        w.author.publish_signed_merge(stage).unwrap(),
        SignedMergeStatus::Published(_)
    ));
    if let Some(row) = inspected_row {
        assert_eq!(w.pin().exists(row).unwrap(), !lost);
        if !insert && !lost {
            assert_eq!(bytes(&w.pin(), row).unwrap(), 7u64.to_le_bytes());
        }
    } else {
        assert!(lost);
    }
}

#[test]
fn a_signed_action_inserts_under_its_declared_subject() {
    signed(true, false);
}

#[test]
fn signed_merges_carry_rows_under_their_original_subject() {
    signed(false, false);
}

#[test]
fn signed_preview_and_landing_drop_rows_whose_witness_left_the_target() {
    signed(false, true);
}

#[test]
fn a_signed_action_cannot_edit_a_landed_row_under_another_subject() {
    let w = apart(false, &OWNERS);
    let source = branch(&w);
    grant(
        &w.home,
        ("signer default", w.author.principal()),
        VIEWER,
        GrantTarget::Scope(ScopeKey::DEFAULT),
    );
    let row = publish(&w, &w.author, 7).unwrap();
    w.author.branches().switch(MAIN).unwrap();
    let refs = w.author.branches().ref_transaction().unwrap();
    let shown = refs.review(source).unwrap();
    let plan = refs.plan_signed_merge(
        &shown,
        [1; 32],
        Sign {
            subject: w.parts[2],
            ops: worth_query_decl::BoundedVec::new(vec![YardOp::SetChunkGap {
                chunk: row,
                gap: 21,
            }])
            .unwrap(),
        },
    );
    assert!(matches!(plan, Err(ref __e) if __e.not_found() == Some(row.id())));
}

#[test]
fn an_explicit_deletion_still_needs_the_original_subjects_write_right() {
    let w = apart(false, &OWNERS[..2]);
    let row = publish(&w, &w.author, 7).unwrap();
    let supplier = user(&w, "supplier", VIEWER, EDITOR);
    let source = branch(&w);
    grant(
        &w.home,
        ("supplier source", supplier.principal()),
        OWNER,
        GrantTarget::Branch(source),
    );
    w.author
        .act(Run::fresh(EditAs {
            subject: w.parts[0],
            ops: worth_query_decl::BoundedVec::new(vec![YardOp::DeleteChunk { chunk: row }])
                .unwrap(),
        }))
        .unwrap();
    let deletion = w.author.pin().unwrap().commit();
    assert!(supplier.branches().cherry_pick(deletion).is_err());
    assert!(supplier
        .branches()
        .merge_branch(source, None, None)
        .is_err());
    assert_eq!(bytes(&w.pin(), row).unwrap(), 7u64.to_le_bytes());
}
