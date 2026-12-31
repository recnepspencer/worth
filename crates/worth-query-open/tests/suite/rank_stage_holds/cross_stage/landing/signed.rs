//! A signed merge action can still remove a reference after review.
use super::*;
use crate::suite::fixture::grant;
use worth_query_decl::Ability;
use worth_query_host::{GrantTarget, SnapshotRead};
use worth_query_ops::OpsRefTransactionExt;
use worth_query_ops::{OpsReadExt, OpsSessionExt};
use worth_query_ops::{SignedMergePreparation, SignedMergeStatus};

#[test]
fn deleting_a_frame_at_signing_withdraws_its_note_before_a_probe_miss() {
    let (
        home,
        Landing {
            s,
            frame,
            first,
            last,
            seen,
        },
    ) = setup_with_home(Route::Probe);
    let _who = s.principal();
    let (out, _) = s
        .act(Run::fresh(Annotate {
            ops: worth_query_decl::BoundedVec::new(vec![
                AnnotateOp::SetBias {
                    member: last,
                    bias: 1,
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
    assert!(pin.name_of(z.id()).unwrap().is_some());

    let branches = s.branches();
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
                plan: text("y:8=z0|y:8"),
            },
            AnnotateOp::RelateNote {
                frame: other,
                stud: z,
            },
        ])
        .unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap();
    assert!(s.pin().unwrap().edge::<Note>(other, z).unwrap());
    branches.switch(MAIN).unwrap();
    s.act(Run::fresh(Annotate::one(AnnotateOp::SetBias {
        member: last,
        bias: 0,
    })))
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(s.pin().unwrap().query(Studs).unwrap().rows().len(), 2);

    let reviewer = principal(&home, "reviewer", &[OWNER, &[Ability::Approve]].concat());
    grant(
        &home,
        ("review plans", reviewer),
        OWNER,
        GrantTarget::Branch(draft),
    );
    let refs = branches.ref_transaction().unwrap();
    let review = refs.review(draft).unwrap();
    assert!(review.conflicts().is_empty());
    seen.lock().unwrap().clear();
    let plan = refs
        .plan_signed_merge(
            &review,
            [1; 32],
            Sign {
                frame,
                delete: other,
            },
        )
        .unwrap();
    home.session(reviewer)
        .unwrap()
        .branches()
        .approve(plan.proposal())
        .unwrap();
    let SignedMergePreparation::Staged(stage, present) = s
        .prepare_signed_merge(&plan, None, |pin| pin.exists(other))
        .unwrap()
    else {
        panic!("expected an approved merge")
    };
    assert!(!present);
    assert!(matches!(
        s.publish_signed_merge(stage).unwrap(),
        SignedMergeStatus::Published(_)
    ));

    let mut steps = seen.lock().unwrap().clone();
    steps.dedup();
    assert!(
        steps.starts_with(&[Step::Original, Step::Empty, Step::Original]),
        "{steps:?}"
    );
    let pin = s.pin().unwrap();
    assert!(!pin.exists(other).unwrap());
    let y = pin.query(Studs).unwrap().rows()[2].id().unwrap();
    assert_eq!(pin.row(y).unwrap().key.as_str(), "y");
    assert_eq!(
        (y != z, pin.name_of(y.id()).unwrap()),
        (true, None),
        "retired {z:?}, current {y:?}"
    );
}
