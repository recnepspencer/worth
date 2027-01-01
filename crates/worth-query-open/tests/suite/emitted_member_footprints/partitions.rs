//! A blind reader may name a stud of another frame in its footprint. That frame's partition never
//! publishes to the reader, so whether the stud stands there changes neither
//! the reader's schedule nor what a reviewer denied that frame sees. A
//! tracer asking that stud's name is refused and learns nothing of the
//! stud's own edges, so no move of the stud wakes it. A merge reviewed by
//! someone denied a frame settles the stages they see as if that frame's
//! layout had not changed.
use super::super::fixture::VIEWER;
use super::*;
use worth_query_decl::Rights;
use worth_query_host::{Grant, GrantTarget, MAIN};

/// What the owner, denied the hidden frame, sees of a merge that edits the
/// visible frame's publisher and reader. The hidden frame's stud stands only
/// if `standing`.
fn review(standing: bool) -> String {
    let w = setup(&RamDisk::new(), &["a:1=a", ""]);
    let who = w.s.principal();
    let out =
        w.s.act(Build {
            ops: worth_query_decl::BoundedVec::new(vec![FrameOp::SeedFrame {
                plans: vec![text("f:3=f")],
            }])
            .unwrap(),
        })
        .unwrap();
    let (hidden, other) = (out.frames[0], out.members[0]);
    let foreign = w.stud("f");
    let (reader, first) = (w.members[1], w.members[0]);
    w.s.act(Build {
        ops: worth_query_decl::BoundedVec::new(vec![
            FrameOp::SetBlind {
                member: reader,
                blind: true,
            },
            FrameOp::SetHost {
                member: reader,
                host: Some(foreign),
            },
            FrameOp::SetAfter {
                member: reader,
                after: Some(first),
            },
        ])
        .unwrap(),
    })
    .unwrap();
    if !standing {
        w.s.act(Build {
            ops: worth_query_decl::BoundedVec::new(vec![FrameOp::SetPlan {
                member: other,
                plan: text(""),
            }])
            .unwrap(),
        })
        .unwrap();
    }
    let branches = w.s.branches();
    let source = branches.create("proposals").unwrap();
    branches.switch(source).unwrap();
    // Lawful one at a time, the two edits arrive together on main.
    w.edit(&[(0, Edit::Plan("a:2=a"))]).unwrap();
    w.edit(&[(1, Edit::Bias(5))]).unwrap();
    branches.switch(MAIN).unwrap();
    let deny = Grant::deny(
        worth_query_host::grant_named(b"hidden frame"),
        who,
        Rights::of(VIEWER),
        GrantTarget::Entity(hidden.id()),
    );
    w.home.govern(|tx| tx.grant(&deny)).unwrap();
    use worth_query_ops::OpsReadExt;
    let before = w.s.pin().unwrap();
    let shown = branches
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let diff = shown.with_candidate(|p| p.diff_from(&before)).unwrap();
    format!("{:?} {diff:?}", shown.conflicts())
}

#[test]
fn a_foreign_stud_standing_or_not_never_reaches_a_reader_or_its_reviewer() {
    assert_eq!(review(true), review(false));
}

#[test]
fn a_reader_naming_a_foreign_stud_still_waits_for_its_own_frame() {
    for standing in [true, false] {
        let w = setup(&RamDisk::new(), &["a:1=a", ""]);
        let out =
            w.s.act(Build {
                ops: worth_query_decl::BoundedVec::new(vec![FrameOp::SeedFrame {
                    plans: vec![text("f:3=f")],
                }])
                .unwrap(),
            })
            .unwrap();
        let other = out.members[0];
        let foreign = w.stud("f");
        // A direct existence read would silently discount the other frame.
        let before = w.s.pin().unwrap().commit();
        let err = w.edit(&[(1, Edit::Host(Some(foreign)))]).err().unwrap();
        crate::suite::fixture::assert_outside_class(&err);
        assert_eq!(w.s.pin().unwrap().commit(), before);
        w.edit(&[(1, Edit::Blind(true)), (1, Edit::Host(Some(foreign)))])
            .unwrap();
        if !standing {
            w.s.act(Build {
                ops: worth_query_decl::BoundedVec::new(vec![FrameOp::SetPlan {
                    member: other,
                    plan: text(""),
                }])
                .unwrap(),
            })
            .unwrap();
        }
        // The other frame's stud is never read from this frame.
        assert_eq!(w.output(1), 0);
        let receipt = w.edit(&[(0, Edit::Plan("a:2=a")), (1, Edit::Bias(5))]);
        assert_eq!(receipt.unwrap().derived().dag_waves, 2);
        assert_eq!(w.output(1), 5);
    }
}

/// What the other frame's writer, denied this frame, is told of each
/// commit that retracts and restores its own stud, while this frame's
/// blind reader names that stud or none.
fn told(named: bool) -> Vec<String> {
    let w = setup(&RamDisk::new(), &["", ""]);
    let who = w.s.principal();
    let out =
        w.s.act(Build {
            ops: worth_query_decl::BoundedVec::new(vec![FrameOp::SeedFrame {
                plans: vec![text("f:3=f")],
            }])
            .unwrap(),
        })
        .unwrap();
    let other = out.members[0];
    let foreign = w.stud("f");
    w.edit(&[(1, Edit::Blind(true))]).unwrap();
    if named {
        w.edit(&[(1, Edit::Host(Some(foreign)))]).unwrap();
    }
    let deny = Grant::deny(
        worth_query_host::grant_named(b"reader frame"),
        who,
        Rights::of(VIEWER),
        GrantTarget::Entity(w.frame.id()),
    );
    w.home.govern(|tx| tx.grant(&deny)).unwrap();
    ["", "f:3=f", "f:4=f"]
        .into_iter()
        .map(|plan| {
            let (_, receipt) =
                w.s.observe_publication(|session| {
                    session.act(Build {
                        ops: worth_query_decl::BoundedVec::new(vec![FrameOp::SetPlan {
                            member: other,
                            plan: text(plan),
                        }])
                        .unwrap(),
                    })
                })
                .map(|(made, receipt)| (made, receipt.unwrap()))
                .unwrap();
            let derived = receipt.derived();
            let shown = (derived.footprint_updates, derived.dag_waves);
            format!("{shown:?} {}", derived.dag_nodes_executed)
        })
        .collect()
}

#[test]
fn a_foreign_writer_learns_nothing_of_a_reader_naming_its_stud() {
    assert_eq!(told(true), told(false));
}

/// [`told`], where the blind reader's tracer asks its host's name.
fn told_by_name(named: bool) -> Vec<String> {
    let home = builder(&RamDisk::new()).bind_row_producer::<Layout>(layout);
    let home = home.bind_producer::<Trace>(|r, id| match r.read_field(id, Member::HOST)? {
        Some(host) => Ok(u64::from(r.name_of::<StudNames>(host.id())?.is_some())),
        None => Ok(2),
    });
    let w = setup_in(home.open().unwrap().0, &["", ""]);
    let who = w.s.principal();
    let out =
        w.s.act(Build {
            ops: worth_query_decl::BoundedVec::new(vec![FrameOp::SeedFrame {
                plans: vec![text("f:3=f")],
            }])
            .unwrap(),
        })
        .unwrap();
    let other = out.members[0];
    let foreign = w.stud("f");
    w.edit(&[(1, Edit::Blind(true))]).unwrap();
    if named {
        let err = w.edit(&[(1, Edit::Host(Some(foreign)))]).err().unwrap();
        crate::suite::fixture::assert_outside_class(&err);
        let pin = w.s.pin().unwrap();
        assert_eq!(pin.output::<Trace>(w.members[1]).unwrap(), Some(2));
    }
    let deny = Grant::deny(
        worth_query_host::grant_named(b"reader frame"),
        who,
        Rights::of(VIEWER),
        GrantTarget::Entity(w.frame.id()),
    );
    w.home.govern(|tx| tx.grant(&deny)).unwrap();
    ["", "f:3=f", "f:4=f"]
        .into_iter()
        .map(|plan| {
            let (_, receipt) =
                w.s.observe_publication(|session| {
                    session.act(Build {
                        ops: worth_query_decl::BoundedVec::new(vec![FrameOp::SetPlan {
                            member: other,
                            plan: text(plan),
                        }])
                        .unwrap(),
                    })
                })
                .map(|(made, receipt)| (made, receipt.unwrap()))
                .unwrap();
            let d = receipt.derived();
            let work = (d.evaluated, d.cut_off, d.verified, d.phases);
            let waves = (d.footprint_updates, d.dag_waves, d.dag_nodes_executed);
            format!("{work:?} {waves:?}")
        })
        .collect()
}

#[test]
fn a_foreign_writer_learns_nothing_of_a_tracer_asking_its_studs_name() {
    assert_eq!(told_by_name(true), told_by_name(false));
}

/// What the owner, denied a second frame, sees of a merge that moves the
/// visible member's bias, which its tracer reads a stage after the
/// layouts; the merge also changes the hidden frame's layout if
/// `hidden_edit`.
fn previewed(hidden_edit: bool) -> String {
    let home = builder(&RamDisk::new()).bind_row_producer::<Layout>(layout);
    let home = home.bind_producer::<Trace>(|r, id| Ok(r.read_field(id, Member::BIAS)?));
    let w = setup_in(home.open().unwrap().0, &["a:1=a"]);
    let who = w.s.principal();
    let out =
        w.s.act(Build {
            ops: worth_query_decl::BoundedVec::new(vec![FrameOp::SeedFrame {
                plans: vec![text("h:2=h")],
            }])
            .unwrap(),
        })
        .unwrap();
    let (hidden, other) = (out.frames[0], out.members[0]);
    let branches = w.s.branches();
    let source = branches.create("proposals").unwrap();
    branches.switch(source).unwrap();
    if hidden_edit {
        w.s.act(Build {
            ops: worth_query_decl::BoundedVec::new(vec![FrameOp::SetPlan {
                member: other,
                plan: text("h:3=h"),
            }])
            .unwrap(),
        })
        .unwrap();
    }
    w.edit(&[(0, Edit::Bias(5))]).unwrap();
    branches.switch(MAIN).unwrap();
    // Main moves on too, so the merge settles what it lands.
    (w.s.act(Build {
        ops: worth_query_decl::BoundedVec::new(vec![FrameOp::InsertFrame { revision: 1 }]).unwrap(),
    }))
    .unwrap();
    let deny = Grant::deny(
        worth_query_host::grant_named(b"hidden frame"),
        who,
        Rights::of(VIEWER),
        GrantTarget::Entity(hidden.id()),
    );
    w.home.govern(|tx| tx.grant(&deny)).unwrap();
    use worth_query_ops::OpsReadExt;
    let before = w.s.pin().unwrap();
    let shown = branches
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let (diff, bias) = shown
        .with_candidate(|p| Ok((p.diff_from(&before)?, p.view(w.members[0])?.bias)))
        .unwrap();
    format!("{:?} {diff:?} {bias:?}", shown.conflicts())
}

#[test]
fn a_reviewer_denied_a_frame_sees_the_same_merge_whether_its_layout_changed() {
    let shown = previewed(false);
    assert!(shown.contains("5"), "{shown}");
    assert_eq!(previewed(true), shown);
}
