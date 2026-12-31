use super::*;
use worth_query_ops::OpsReadExt;
use worth_query_ops::PinnedSnapshotOpsExt;

#[test]
fn hidden_library_breaks_have_one_denial_and_no_disclosed_work_or_witness() {
    fn observe(copies: usize) -> (String, u64) {
        let home = open(&RamDisk::new());
        let (s, w) = drawing(&home);
        let part = GrantTarget::Entity(w.model.id());
        let deny = |label, ability| {
            home.govern(|tx| {
                tx.grant(&Grant::deny(
                    worth_query_host::grant_named(label),
                    s.principal(),
                    Rights::of(&[ability]),
                    part,
                ))
            })
            .map(|_| ())
            .unwrap()
        };
        deny(b"read-only", Ability::Write);
        let out = edit(
            &s,
            Edit {
                batch: PickOps {
                    ops: vec![PickOp::CreateUsageBatch {
                        revision: 3,
                        part: w.model,
                        root: w.root,
                        copies: copies as u32,
                    }],
                },
            },
        )
        .unwrap();
        let (assembly, uses) = (out.models[0], out.usages);
        home.govern(|tx| tx.revoke(part, worth_query_host::grant_named(b"read-only")))
            .unwrap();
        w.split(&s);
        let issued = s.pin().unwrap().named::<Faces>(w.left).unwrap();
        deny(b"private", Ability::Read);
        assert!(edit(
            &s,
            SetUsageTarget {
                usage: uses[0],
                target: issued,
                require_unbroken: None,
            },
        )
        .is_err());
        let pin = s.pin().unwrap();
        assert!(pin.named::<Faces>(w.left).is_err());
        assert!(matches!(
            pin.picked(uses[0], Usage::TARGET).unwrap(),
            Picked::Withheld
        ));
        let before = pin.aspects_read().unwrap();
        assert!(pin
            .broken_references::<Resolve, _>(assembly)
            .unwrap()
            .is_empty());
        let work = pin.aspects_read().unwrap() - before;
        let error = edit(
            &s,
            RequireUnbrokenResolve {
                owner: assembly,
                via_part: false,
            },
        )
        .unwrap_err();
        assert_eq!(error.spec().gate_subject, None);
        assert_eq!(error.spec().gate_reason, None);
        (format!("{error:?}"), work)
    }
    assert_eq!(observe(1), observe(3));
}

#[test]
fn a_private_break_before_a_public_one_does_not_change_the_scoped_witness() {
    let home = open(&RamDisk::new());
    let (s, w) = drawing(&home);
    let assembly = edit(
        &s,
        Edit {
            batch: PickOps {
                ops: vec![PickOp::InsertModel { revision: 3 }],
            },
        },
    )
    .unwrap()
    .models[0];
    let mut entries = ["first", "second"].map(|key| {
        let out = edit(
            &s,
            Edit {
                batch: PickOps {
                    ops: vec![PickOp::InsertPartFaceUsage {
                        assembly,
                        key: crate::suite::fixture::text(key),
                    }],
                },
            },
        )
        .unwrap();
        (out.usages[0], out.models[0], out.faces[0])
    });
    entries.sort_by_key(|(row, _, _)| row.id());
    let [(first, private, face), (second, _, other)] = entries;
    edit(
        &s,
        Edit {
            batch: PickOps {
                ops: vec![
                    PickOp::DeleteFace { face },
                    PickOp::DeleteFace { face: other },
                ],
            },
        },
    )
    .unwrap();
    let witness = || {
        edit(
            &s,
            RequireUnbrokenResolve {
                owner: assembly,
                via_part: false,
            },
        )
        .unwrap_err()
        .spec()
        .gate_subject
    };
    assert_eq!(witness(), Some(first.id()));
    home.govern(|tx| {
        tx.grant(&Grant::deny(
            worth_query_host::grant_named(b"private"),
            s.principal(),
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(private.id()),
        ))
    })
    .unwrap();
    assert_eq!(witness(), Some(second.id()));
    let pin = s.pin().unwrap();
    assert_eq!(pin.picked(first, Usage::TARGET).unwrap(), Picked::Withheld);
    assert_eq!(pin.picked(second, Usage::TARGET).unwrap(), Picked::Gone);
    assert!(pin
        .broken_references::<Resolve, _>(w.model)
        .unwrap()
        .is_empty());
}

#[test]
fn a_hidden_supplier_break_neither_wakes_the_assembly_nor_creates_a_delta() {
    use crate::suite::fixture::{grant, principal, VIEWER};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use worth_query_host::{Frame, Pace};
    for split in [true, false] {
        let home = open(&RamDisk::new());
        let (s, w) = drawing(&home);
        let usage = edit(
            &s,
            Edit {
                batch: PickOps {
                    ops: vec![PickOp::CreateUsageBatch {
                        revision: 7,
                        part: w.model,
                        root: w.root,
                        copies: 1,
                    }],
                },
            },
        )
        .unwrap()
        .usages[0];
        let who = principal(&home, "subscriber", VIEWER);
        grant(
            &home,
            ("subscribe", who),
            VIEWER,
            GrantTarget::Branch(w.branch),
        );
        let viewer = home.session(who).unwrap();
        viewer.branches().switch(w.branch).unwrap();
        home.govern(|tx| {
            tx.grant(&Grant::deny(
                worth_query_host::grant_named(b"hidden"),
                who,
                Rights::of(&[Ability::Read]),
                GrantTarget::Entity(w.model.id()),
            ))
        })
        .unwrap();
        let before = viewer.pin().unwrap();
        assert!(before.exists(usage).unwrap());
        assert_eq!(
            before.picked(usage, Usage::TARGET).unwrap(),
            Picked::Withheld
        );
        let mut hidden = viewer.live(Usages, Pace::immediate()).unwrap();
        let mut visible = s.live(Usages, Pace::immediate()).unwrap();
        let counters = [&mut hidden, &mut visible].map(|page| {
            let counter = Arc::new(AtomicUsize::new(0));
            let wakes = counter.clone();
            page.on_dirty(move || {
                wakes.fetch_add(1, Ordering::SeqCst);
            })
            .unwrap();
            let _ = page.poll().unwrap();
            counter.store(0, Ordering::SeqCst);
            counter
        });
        if split {
            w.split(&s);
        } else {
            edit(&s, DeleteFace { face: w.root }).unwrap();
        }
        assert_eq!(counters[0].load(Ordering::SeqCst), 0);
        assert!(counters[1].load(Ordering::SeqCst) > 0);
        assert!(matches!(hidden.poll().unwrap(), Frame::Quiet));
        assert!(!matches!(visible.poll().unwrap(), Frame::Quiet));
        let after = viewer.pin().unwrap();
        assert!(after.diff_from(&before).unwrap().is_empty());
    }
}

#[test]
fn a_saved_pick_choice_disappears_with_supplier_authority() {
    use worth_query_host::Side;
    let home = open(&RamDisk::new());
    let (s, w) = drawing(&home);
    let usage = edit(
        &s,
        Edit {
            batch: PickOps {
                ops: vec![PickOp::CreateUsageBatch {
                    revision: 7,
                    part: w.model,
                    root: w.root,
                    copies: 1,
                }],
            },
        },
    )
    .unwrap()
    .usages[0];
    w.split(&s);
    let fork = s.branches().create("other").unwrap();
    for (branch, face) in [(fork, w.left), (w.branch, w.right)] {
        s.branches().switch(branch).unwrap();
        edit(
            &s,
            Edit {
                batch: PickOps {
                    ops: vec![PickOp::SetUsageTargetFromFace { usage, face }],
                },
            },
        )
        .unwrap();
    }
    let branches = s.branches();
    let review = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    let conflict = review
        .conflicts()
        .iter()
        .find(|c| c.matches_field(Usage::TARGET) == Some(usage))
        .unwrap();
    let mut choices = review.clone_merge().unwrap();
    choices.resolve(conflict, Side::Source).unwrap();
    let _ = branches.save_merge_review_choices(&choices).unwrap();
    assert!(branches.resume_merge_review(fork).unwrap().is_some());
    home.govern(|tx| {
        tx.grant(&Grant::deny(
            worth_query_host::grant_named(b"hidden"),
            s.principal(),
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(w.model.id()),
        ))
    })
    .unwrap();
    assert!(branches.resume_merge_review(fork).unwrap().is_none());
    assert!(branches.save_merge_review_choices(&choices).is_err());
}
