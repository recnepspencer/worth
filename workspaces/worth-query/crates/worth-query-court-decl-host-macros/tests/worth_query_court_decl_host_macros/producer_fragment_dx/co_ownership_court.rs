//! A producer's keyed child and its source retire through the same commit.
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationRequestQueryDenial,
    branches::{
        BranchDenial, BranchName, CherryPickOptions, CherryPickParent, MergeDenial, MergeOutcome,
        PreviewOutcome, RefSpec,
    },
    WorthQuerySessionRunDenial, DEFAULT_HOST_EXECUTION_POLICY,
};
use worth_relational::facade::publication::AuthoredRetirementRefusal;

use super::{
    create_sketch::CreateSketch,
    retirement::{Discard, ReadOutlineByKey},
    schema::{ReadSketch, SketchView},
    Sketches, Solved, Store, WorthQueryApplicationUncommitted, SKETCH,
};

#[test]
fn keyed_producer_children_keep_source_ownership_through_merge_and_reopen() {
    for store in [Store::Memory, Store::Directory] {
        let sketches = Sketches::open(store, "keyed-source-ownership");
        sketches.draw(&["line"]);
        // The preserve producer seeks both its keyed child and an absent key
        // against the applied solve before publishing the next outline.
        sketches.solve("line", Solved::Approximate(9));
        let before = sketches
            .outline()
            .expect("the coupled producer kept the outline");
        assert_eq!(before.captured, "1/line#1=approximate 9");

        let sketches = sketches.reopen();
        assert_eq!(sketches.outline(), Some(before.clone()));
        sketches.solve("line", Solved::Approximate(10));
        assert_eq!(
            sketches.outline().unwrap().captured,
            "1/line#1=approximate 10"
        );

        assert_direct_delete_refused(&sketches.session());
        merge_authored_branches(&sketches);
        let surviving = sketches
            .outline()
            .expect("the merged source still owns its outline");

        let sketches = sketches.reopen();
        assert_eq!(sketches.outline(), Some(surviving));
        // This decision seeks the owning key on a cold, merged predecessor.
        sketches.solve("line", Solved::Approximate(11));
        sketches
            .session()
            .run(Discard {
                sketch: SKETCH,
                entire_sketch: true,
                extra: None,
            })
            .expect("the source, owning edge and producer child retire atomically");
        assert_retired(&sketches.session());

        if matches!(store, Store::Directory) {
            sketches
                .home
                .checkpoint(DEFAULT_HOST_EXECUTION_POLICY)
                .unwrap();
        }
        let sketches = sketches.reopen();
        assert_retired(&sketches.session());
        assert_authored_sketches(&sketches.session());
    }
}

fn merge_authored_branches(sketches: &Sketches) {
    let session = sketches.session();
    let main = session.branch();
    let branches = session.branches();
    let side = branches
        .create_branch(
            main,
            &BranchName::new("side-sketch").unwrap(),
            branches.observe(main).unwrap().revision(),
        )
        .unwrap()
        .branch();
    session
        .run(CreateSketch {
            source: SKETCH,
            new_sketch: 4,
        })
        .unwrap();
    sketches
        .session()
        .on_branch(side)
        .run(CreateSketch {
            source: SKETCH,
            new_sketch: 5,
        })
        .unwrap();
    let PreviewOutcome::Preview(preview) = branches.preview_merge(main, side).unwrap() else {
        panic!("both branch heads are stable");
    };
    let outcome = branches
        .merge(main, side, preview.review().unwrap())
        .unwrap();
    let MergeOutcome::Merged {
        commit: Some(commit),
        ..
    } = outcome
    else {
        panic!("expected a two-parent merge: {outcome:?}");
    };
    assert_authored_sketches(&session);
    let revision = branches.observe(main).unwrap().revision();
    let refuse = |parent| {
        branches
            .cherry_pick(
                main,
                revision,
                &RefSpec::History(commit),
                parent,
                CherryPickOptions::default(),
            )
            .expect_err("the merge has exactly two named parents")
    };
    assert!(matches!(
        refuse(CherryPickParent::Single),
        BranchDenial::Merge(MergeDenial::ParentNotNamed)
    ));
    assert!(matches!(
        refuse(CherryPickParent::Mainline(2)),
        BranchDenial::Merge(MergeDenial::NoSuchParent { index: 2 })
    ));
}

fn assert_authored_sketches(session: &super::Session<'_, super::SketchProgram>) {
    for id in [4, 5] {
        assert_eq!(
            session.query(ReadSketch { sketch: id }).unwrap(),
            [SketchView { id }]
        );
    }
}

fn assert_direct_delete_refused(session: &super::Session<'_, super::SketchProgram>) {
    let before = session.query(ReadOutlineByKey { sketch: SKETCH }).unwrap();
    let refusal = session
        .run(Discard {
            sketch: SKETCH,
            entire_sketch: false,
            extra: None,
        })
        .expect_err("the child remains owned by the source's publication");
    let WorthQuerySessionRunDenial::Uncommitted(uncommitted) = refusal else {
        panic!("expected an authored retirement refusal: {refusal:?}");
    };
    let WorthQueryApplicationUncommitted::Denied(denial) = *uncommitted else {
        panic!("expected an authored retirement refusal: {uncommitted:?}");
    };
    assert!(matches!(
        denial
            .authored_retirement_error()
            .and_then(|error| error.authored_retirement_refusal()),
        Some(AuthoredRetirementRefusal::OwnedPublicationRequiresCascade { .. })
    ));
    assert_eq!(
        session.query(ReadOutlineByKey { sketch: SKETCH }).unwrap(),
        before
    );
}

fn assert_retired(session: &super::Session<'_, super::SketchProgram>) {
    assert!(matches!(
        session.query(ReadSketch { sketch: SKETCH }),
        Err(WorthQueryApplicationRequestQueryDenial::ScopeResolution(_))
    ));
    assert!(matches!(
        session.query(ReadOutlineByKey { sketch: SKETCH }),
        Err(WorthQueryApplicationRequestQueryDenial::ScopeResolution(_))
    ));
}
