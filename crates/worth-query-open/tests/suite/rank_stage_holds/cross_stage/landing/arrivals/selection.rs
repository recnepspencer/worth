use super::*;
use worth_query_ops::OpsReadExt;

/// The merged plan names z0 under another key, so only the name restores
/// the stud. The Note that landed with it waits out the miss.
#[test]
fn a_merged_note_waits_for_a_stud_that_only_its_name_restores() {
    let Landing {
        s,
        frame,
        first,
        last,
        seen,
    } = setup(Route::Probe);
    let _who = s.principal();
    let branches = s.branches();
    s.act(Run::fresh(Annotate::one(AnnotateOp::SetBias {
        member: last,
        bias: 1,
    })))
    .and_then(Acted::executed)
    .unwrap();
    let pin = s.pin().unwrap();
    let z = pin.query(Studs).unwrap().rows()[2].id().unwrap();
    let name = pin.name_of(z.id()).unwrap();
    assert!(name.is_some());
    let draft = branches.create("plans").unwrap();
    branches.switch(draft).unwrap();
    s.act(Run::fresh(Annotate {
        ops: worth_query_decl::BoundedVec::new(vec![
            AnnotateOp::SetPlan {
                member: first,
                plan: text("t:2"),
            },
            AnnotateOp::SetPlan {
                member: last,
                plan: text("y:8=z0"),
            },
            AnnotateOp::RelateNote { frame, stud: z },
        ])
        .unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap();
    branches.switch(MAIN).unwrap();
    s.act(Run::fresh(Annotate::one(AnnotateOp::SetBias {
        member: last,
        bias: 0,
    })))
    .and_then(Acted::executed)
    .unwrap();
    assert!(!s.pin().unwrap().exists(z).unwrap());
    seen.lock().unwrap().clear();
    branches.merge_branch(draft, None, None).unwrap();
    let mut steps = seen.lock().unwrap().clone();
    steps.dedup();
    assert_eq!(steps, [Step::Original, Step::Empty, Step::Original]);
    let pin = s.pin().unwrap();
    let y = pin.query(Studs).unwrap().rows()[2].id().unwrap();
    assert_eq!(pin.row(y).unwrap().key.as_str(), "y");
    assert_eq!((y, pin.name_of(y.id()).unwrap()), (z, name));
    assert!(pin.edge::<Note>(frame, z).unwrap());
}

#[test]
fn refusing_a_note_to_a_deleted_frame_cannot_supply_an_arrival() {
    resolve_note(worth_query_host::Side::Target);
}

#[test]
fn choosing_a_note_from_one_merge_base_preserves_its_endpoint_through_a_miss() {
    resolve_note(worth_query_host::Side::Source);
}
