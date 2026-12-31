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
    let who = s.principal();
    let (other, _) = s
        .act(Run::fresh(who, Annotate {}), |d, _| {
            d.set(last, Member::BIAS, 1)?;
            d.insert(Frame { revision: 0 })
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let z = pin.query(Studs).unwrap().rows()[2].id().unwrap();
    assert!(pin.name_of(z.id()).unwrap().is_some());

    let branches = s.branches();
    let draft = branches.create("plans").unwrap();
    branches.switch(draft).unwrap();
    s.act(Run::fresh(who, Annotate {}), |d, _| {
        d.set(first, Member::PLAN, text("t:2"))?;
        d.set(last, Member::PLAN, text("y:8=z0|y:8"))?;
        d.relate::<Note>(other, z)
    })
    .and_then(Acted::executed)
    .unwrap();
    assert!(s.pin().unwrap().edge::<Note>(other, z).unwrap());
    branches.switch(MAIN).unwrap();
    s.act(Run::fresh(who, Annotate {}), |d, _| {
        d.set(last, Member::BIAS, 0)
    })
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
        .plan_signed_merge(&review, [1; 32], frame.id(), Sign {}, |d, _| {
            d.delete(other)
        })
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
