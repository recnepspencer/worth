//! Removing a row on main puts its ownership key in the merge plan.
//! Only a source change, including a new reference, can bring it back.
use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsReadExt;

#[test]
fn a_merge_cannot_give_a_target_only_retirement_to_an_unnamed_row() {
    land(Change::Merge);
}

#[test]
fn adopting_a_gesture_cannot_give_a_target_only_retirement_to_an_unnamed_row() {
    land(Change::Adopt);
}

#[test]
fn a_merged_note_brings_its_unchanged_endpoint_through_a_probe_miss() {
    land(Change::Note);
}

#[test]
fn merging_a_removed_note_cannot_bring_back_its_endpoint() {
    land(Change::MergeRemoval);
}

#[test]
fn picking_a_removed_note_cannot_bring_back_its_endpoint() {
    land(Change::PickRemoval);
}

#[test]
fn a_row_unchanged_since_one_merge_base_cannot_supply_an_arrival() {
    land(Change::CrissCross);
}

#[test]
fn a_restamped_row_kept_from_one_merge_base_cannot_supply_an_arrival() {
    land(Change::ReverseCrissCross);
}

#[test]
fn picking_a_merge_that_restamped_a_note_cannot_bring_back_its_endpoint() {
    land(Change::PickRestamped);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Merge,
    Adopt,
    Note,
    MergeRemoval,
    PickRemoval,
    CrissCross,
    ReverseCrissCross,
    PickRestamped,
}

fn land(change: Change) {
    let Landing {
        s,
        frame,
        first,
        last,
        seen,
    } = setup(Route::Probe);
    let _who = s.principal();
    let branches = s.branches();
    let fixed = |bias| {
        s.act(Run::fresh(Annotate::one(AnnotateOp::SetBias {
            member: last,
            bias,
        })))
        .and_then(Acted::executed)
        .unwrap();
    };
    let crossed = matches!(change, Change::CrissCross | Change::ReverseCrissCross);
    let draft = if crossed {
        // Fork before z exists. Main changes the frame (base one), while
        // the draft gains z (base two). Merge the original heads both ways.
        let draft = branches.create("plans").unwrap();
        s.act(Run::fresh(Annotate::one(AnnotateOp::SetFrameRevision {
            frame,
            revision: 1,
        })))
        .and_then(Acted::executed)
        .unwrap();
        branches.switch(draft).unwrap();
        Some(draft)
    } else {
        None
    };
    fixed(if change == Change::Note { 2 } else { 1 });
    let pin = s.pin().unwrap();
    let original = pin.query(Studs).unwrap().rows()[2].id().unwrap();
    let name = pin.name_of(original.id()).unwrap();
    assert_eq!(name.is_some(), change != Change::Note);

    let remove = matches!(change, Change::MergeRemoval | Change::PickRemoval);
    if remove {
        s.act(Run::fresh(Annotate::one(AnnotateOp::RelateNote {
            frame,
            stud: original,
        })))
        .and_then(Acted::executed)
        .unwrap();
        assert!(s.pin().unwrap().edge::<Note>(frame, original).unwrap());
    }

    // The fixed placement keeps z unchanged on the source. The target drops it
    // by clearing the override, so only the landing runs the new plan.
    let plan = || {
        let mut ops = vec![AnnotateOp::SetPlan {
            member: first,
            plan: text("t:2"),
        }];
        if remove {
            ops.push(AnnotateOp::UnrelateNote {
                frame,
                stud: original,
            });
        }
        if change == Change::PickRestamped {
            ops.push(AnnotateOp::RelateNote {
                frame,
                stud: original,
            });
        }
        if change == Change::Note {
            ops.push(AnnotateOp::SetPlan {
                member: last,
                plan: text("z:9"),
            });
            ops.push(AnnotateOp::RelateNote {
                frame,
                stud: original,
            });
        } else {
            ops.push(AnnotateOp::SetPlan {
                member: last,
                plan: text("y:8=z0|y:8"),
            });
        }
        Annotate {
            ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
        }
    };
    let retire = || {
        fixed(0);
        assert_eq!(s.pin().unwrap().query(Studs).unwrap().rows().len(), 2);
        seen.lock().unwrap().clear();
    };
    if change == Change::Adopt {
        let gesture = s.begin_gesture().unwrap();
        gesture
            .act(Run::fresh(plan()))
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(
            gesture.pin().unwrap().query(Studs).unwrap().rows()[2]
                .id()
                .unwrap(),
            original
        );
        retire();
        gesture.adopt(None).unwrap();
    } else {
        let draft = if let Some(draft) = draft {
            let second = branches.create("with-z").unwrap();
            branches.merge_branch(MAIN, None, None).unwrap();
            branches.switch(MAIN).unwrap();
            branches.merge_branch(second, None, None).unwrap();
            assert_eq!(
                s.pin().unwrap().query(Studs).unwrap().rows()[2]
                    .id()
                    .unwrap(),
                original
            );
            draft
        } else {
            branches.create("plans").unwrap()
        };
        // Main took z from the draft at a new stamp. The draft still
        // holds the original write. Exercise each as the incoming side.
        let (from, into) = if change == Change::ReverseCrissCross {
            (MAIN, draft)
        } else {
            (draft, MAIN)
        };
        branches.switch(from).unwrap();
        let with_note = if change == Change::PickRestamped {
            let with_note = branches.create("with-note").unwrap();
            branches.switch(with_note).unwrap();
            s.act(Run::fresh(Annotate::one(AnnotateOp::RelateNote {
                frame,
                stud: original,
            })))
            .and_then(Acted::executed)
            .unwrap();
            branches.switch(from).unwrap();
            // Advance one branch so the two edge writes have different stamps.
            s.act(Run::fresh(Annotate::one(AnnotateOp::SetFrameRevision {
                frame,
                revision: 1,
            })))
            .and_then(Acted::executed)
            .unwrap();
            Some(with_note)
        } else {
            None
        };
        s.act(Run::fresh(plan())).and_then(Acted::executed).unwrap();
        assert_eq!(
            s.pin().unwrap().query(Studs).unwrap().rows()[2]
                .id()
                .unwrap(),
            original
        );
        if let Some(with_note) = with_note {
            // Both sides added the same Note, so the merge's first
            // parent already had the edge that the merge restamps.
            branches.switch(with_note).unwrap();
            assert!(s.pin().unwrap().edge::<Note>(frame, original).unwrap());
            branches.merge_branch(from, None, None).unwrap();
            assert!(s.pin().unwrap().edge::<Note>(frame, original).unwrap());
        }
        let source = s.pin().unwrap();
        if remove {
            assert!(!source.edge::<Note>(frame, original).unwrap());
        }
        branches.switch(into).unwrap();
        retire();
        if matches!(change, Change::PickRemoval | Change::PickRestamped) {
            branches.cherry_pick(source.commit()).unwrap();
        } else if crossed {
            use worth_query_host::{LandingOutcome, Side};
            assert_eq!(branches.divergence(from).unwrap().bases.len(), 2);
            let review = branches
                .review(worth_query_host::ReviewTarget::Merge(from))
                .unwrap();
            let conflicts = review.conflicts();
            assert_eq!(conflicts.len(), 1, "{conflicts:?}");
            assert_eq!(conflicts[0].matches_field(Member::BIAS), Some(last));
            let mut choices = review.clone_merge().unwrap();
            choices.resolve(&conflicts[0], Side::Target).unwrap();
            seen.lock().unwrap().clear();
            assert!(matches!(
                choices.commit(None, None).unwrap(),
                LandingOutcome::Landed { .. }
            ));
        } else {
            branches.merge_branch(from, None, None).unwrap();
        }
    }

    let mut steps = seen.lock().unwrap().clone();
    steps.dedup();
    // A reviewed merge can also run the probe during preview.
    let wave = [Step::Original, Step::Empty, Step::Original];
    if crossed {
        assert!(steps.starts_with(&wave), "{steps:?}");
    } else {
        assert_eq!(steps, wave);
    }
    let pin = s.pin().unwrap();
    let current = pin.query(Studs).unwrap().rows()[2].id().unwrap();
    let current_name = pin.name_of(current.id()).unwrap();
    if change == Change::Note {
        assert_eq!((current, current_name), (original, None));
        assert!(pin.edge::<Note>(frame, original).unwrap());
    } else {
        assert_eq!(pin.row(current).unwrap().key.as_str(), "y");
        assert_eq!(
            (current != original, current_name),
            (true, None),
            "original {original:?}, current {current:?}"
        );
    }
}

fn resolve_note(side: worth_query_host::Side) {
    use worth_query_host::{LandingOutcome, Side};
    let Landing {
        s,
        frame,
        first,
        last,
        seen,
    } = setup(Route::Probe);
    let _who = s.principal();
    let branches = s.branches();
    let keep = side == Side::Source;
    let (out, _) = s
        .act(Run::fresh(Annotate {
            ops: worth_query_decl::BoundedVec::new(vec![
                AnnotateOp::SetBias {
                    member: last,
                    bias: if keep { 2 } else { 1 },
                },
                AnnotateOp::InsertFrame { revision: 0 },
            ])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let other = out.frames[0];
    let pin = s.pin().unwrap();
    let z = pin.query(Studs).unwrap().rows()[2].id().unwrap();
    assert_eq!(pin.name_of(z.id()).unwrap().is_none(), keep);
    let draft = branches.create("plans").unwrap();
    if keep {
        // Only one of the two bases has the Note. Both merge heads
        // inherit it before main retires the stud and drops its link.
        s.act(Run::fresh(Annotate::one(AnnotateOp::SetFrameRevision {
            frame,
            revision: 1,
        })))
        .and_then(Acted::executed)
        .unwrap();
        branches.switch(draft).unwrap();
        s.act(Run::fresh(Annotate::one(AnnotateOp::RelateNote {
            frame: other,
            stud: z,
        })))
        .and_then(Acted::executed)
        .unwrap();
        let linked = branches.create("linked").unwrap();
        branches.merge_branch(MAIN, None, None).unwrap();
        branches.switch(MAIN).unwrap();
        branches.merge_branch(linked, None, None).unwrap();
        assert!(s.pin().unwrap().edge::<Note>(other, z).unwrap());
    }
    branches.switch(draft).unwrap();
    let mut ops = vec![AnnotateOp::SetPlan {
        member: first,
        plan: text("t:2"),
    }];
    if keep {
        ops.push(AnnotateOp::SetPlan {
            member: last,
            plan: text("z:9"),
        });
    } else {
        ops.push(AnnotateOp::RelateNote {
            frame: other,
            stud: z,
        });
        ops.push(AnnotateOp::SetPlan {
            member: last,
            plan: text("y:8=z0|y:8"),
        });
    }
    s.act(Run::fresh(Annotate {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap();
    assert!(s.pin().unwrap().edge::<Note>(other, z).unwrap());
    branches.switch(MAIN).unwrap();
    let mut ops = Vec::new();
    if !keep {
        ops.push(AnnotateOp::DeleteFrame { frame: other });
    }
    ops.push(AnnotateOp::SetBias {
        member: last,
        bias: 0,
    });
    s.act(Run::fresh(Annotate {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(s.pin().unwrap().query(Studs).unwrap().rows().len(), 2);
    let review = branches
        .review(worth_query_host::ReviewTarget::Merge(draft))
        .unwrap();
    let mut choices = review.clone_merge().unwrap();
    assert!(!review.conflicts().is_empty(), "{:?}", review.conflicts());
    for conflict in review.conflicts() {
        if keep {
            assert!(
                matches!(conflict, worth_query_host::Conflict::Relation { .. }),
                "{conflict:?}"
            );
        } else {
            assert!(
                matches!(
                    conflict,
                    worth_query_host::Conflict::Delete { .. }
                        | worth_query_host::Conflict::Relation { .. }
                ),
                "{conflict:?}"
            );
        }
        choices.resolve(conflict, side).unwrap();
    }
    seen.lock().unwrap().clear();
    let result = choices.commit(None, None).unwrap();
    assert!(
        matches!(result, LandingOutcome::Landed { .. }),
        "{result:?}"
    );
    let mut steps = seen.lock().unwrap().clone();
    steps.dedup();
    assert!(
        steps.starts_with(&[Step::Original, Step::Empty, Step::Original]),
        "{steps:?}"
    );
    let pin = s.pin().unwrap();
    let current = pin.query(Studs).unwrap().rows()[2].id().unwrap();
    if keep {
        assert_eq!(current, z);
        assert!(pin.edge::<Note>(other, z).unwrap());
    } else {
        assert!(!pin.exists(other).unwrap());
        assert_eq!(pin.row(current).unwrap().key.as_str(), "y");
        assert_eq!(
            (current != z, pin.name_of(current.id()).unwrap()),
            (true, None),
            "retired {z:?}, current {current:?}"
        );
    }
}

mod selection;
