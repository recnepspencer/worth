//! Replaying edits selects only their writes. A retired birth visible
//! elsewhere in the source snapshot cannot supply an incoming row.
use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsReadExt;

#[test]
fn a_revert_does_not_import_an_untouched_birth_from_its_parent() {
    replay(Replay::Revert);
}

#[test]
fn a_cherry_pick_does_not_import_an_untouched_birth_from_its_source() {
    replay(Replay::Pick);
}

#[derive(Clone, Copy)]
enum Replay {
    Revert,
    Pick,
}

fn replay(replay: Replay) {
    let Landing {
        s,
        first,
        last,
        seen,
        ..
    } = setup(Route::Probe);
    let _who = s.principal();
    let branches = s.branches();
    let change = |active: bool, fixed: bool| {
        s.act(Run::fresh(Annotate {
            ops: worth_query_decl::BoundedVec::new(vec![
                AnnotateOp::SetPlan {
                    member: first,
                    plan: text(if active { "t:2" } else { "t:1" }),
                },
                AnnotateOp::SetPlan {
                    member: last,
                    plan: text(if active { "z:9=z0|z:9" } else { "" }),
                },
                AnnotateOp::SetBias {
                    member: last,
                    bias: u64::from(fixed),
                },
            ])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    };
    let z = || {
        s.pin().unwrap().query(Studs).unwrap().rows()[2]
            .id()
            .unwrap()
    };

    // Both sides of the selected edit have the same fixed z. Revert
    // returns to the active plan, while pick brings it from the draft.
    let undo = matches!(replay, Replay::Revert);
    change(undo, true);
    let retired = z();
    let name = s.pin().unwrap().name_of(retired.id()).unwrap().unwrap();
    if !undo {
        let draft = branches.create("plans").unwrap();
        branches.switch(draft).unwrap();
    }
    change(!undo, true);
    assert_eq!(z(), retired);
    let selected = s.pin().unwrap().commit();
    if !undo {
        branches.switch(MAIN).unwrap();
    }
    // Only the third input changes on main. This retires z0.
    change(false, false);
    assert_eq!(s.pin().unwrap().query(Studs).unwrap().rows().len(), 2);
    seen.lock().unwrap().clear();
    match replay {
        Replay::Revert => branches.revert_commit(selected).unwrap(),
        Replay::Pick => branches.cherry_pick(selected).unwrap(),
    };
    let mut steps = seen.lock().unwrap().clone();
    steps.dedup();
    assert_eq!(steps, [Step::Original, Step::Empty, Step::Original]);
    let fresh = z();
    assert_ne!(fresh, retired);
    assert_eq!(s.pin().unwrap().name_of(fresh.id()).unwrap(), None);

    // The old birth must still be available beside the new unnamed z.
    s.act(Run::fresh(Annotate::one(AnnotateOp::SetPlan {
        member: last,
        plan: text("y:8=z0 z:9"),
    })))
    .and_then(Acted::executed)
    .unwrap();
    let pin = s.pin().unwrap();
    let studs = pin.query(Studs).unwrap();
    assert_eq!(studs.rows()[2].id().unwrap(), retired);
    assert_eq!(pin.name_of(retired.id()).unwrap(), Some(name));
    assert_eq!(studs.rows()[3].id().unwrap(), fresh);
}

#[test]
fn a_cherry_picked_note_brings_its_unnamed_stud_through_a_probe_miss() {
    let Landing {
        s,
        frame,
        first,
        last,
        seen,
    } = setup(Route::Probe);
    let _who = s.principal();
    let branches = s.branches();
    let draft = branches.create("annotated").unwrap();
    branches.switch(draft).unwrap();
    // The pick excludes the fixed placement, but includes a reference to it.
    s.act(Run::fresh(Annotate::one(AnnotateOp::SetBias {
        member: last,
        bias: 2,
    })))
    .and_then(Acted::executed)
    .unwrap();
    let linked = s.pin().unwrap().query(Studs).unwrap().rows()[2]
        .id()
        .unwrap();
    s.act(Run::fresh(Annotate {
        ops: worth_query_decl::BoundedVec::new(vec![
            AnnotateOp::SetPlan {
                member: first,
                plan: text("t:2"),
            },
            AnnotateOp::SetPlan {
                member: last,
                plan: text("z:9"),
            },
            AnnotateOp::RelateNote {
                frame,
                stud: linked,
            },
        ])
        .unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap();
    let selected = s.pin().unwrap().commit();
    branches.switch(MAIN).unwrap();
    seen.lock().unwrap().clear();
    branches.cherry_pick(selected).unwrap();
    let mut steps = seen.lock().unwrap().clone();
    steps.dedup();
    assert_eq!(steps, [Step::Original, Step::Empty, Step::Original]);
    let pin = s.pin().unwrap();
    assert_eq!(pin.query(Studs).unwrap().rows()[2].id().unwrap(), linked);
    assert_eq!(pin.name_of(linked.id()).unwrap(), None);
    assert!(pin.edge::<Note>(frame, linked).unwrap());
}
