use super::*;
use worth_query_ops::PinnedSnapshotOpsExt;
use worth_query_ops::{OpsDraftAdvancedExt, OpsReadExt};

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
        let (assembly, uses) = edit(&s, |d| {
            let assembly = d.insert(Model { revision: 3 })?;
            let target = d.named::<Faces>(w.root)?;
            let mut uses = Vec::new();
            for _ in 0..copies {
                uses.push(
                    d.insert(
                        NewUsage {
                            assembly,
                            part: w.model,
                            target,
                        }
                        .build()?,
                    )?,
                );
            }
            Ok((assembly, uses))
        })
        .unwrap();
        home.govern(|tx| tx.revoke(part, worth_query_host::grant_named(b"read-only")))
            .unwrap();
        w.split(&s);
        let issued = s.pin().unwrap().named::<Faces>(w.left).unwrap();
        deny(b"private", Ability::Read);
        assert!(edit(&s, |d| d.set(uses[0], Usage::TARGET, issued)).is_err());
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
        let error = edit(&s, |d| d.require_unbroken::<Resolve, _>(assembly)).unwrap_err();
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
    let assembly = edit(&s, |d| d.insert(Model { revision: 3 })).unwrap();
    let mut entries = [b"first".as_slice(), b"second"].map(|key| {
        edit(&s, |d| {
            let part = d.insert(Model { revision: 1 })?;
            let face = d.insert(Face {
                model: part,
                area: 5,
            })?;
            d.name_entity(face, "pick.faces", key)?;
            let target = d.named::<Faces>(face)?;
            let row = d.insert(
                NewUsage {
                    assembly,
                    part,
                    target,
                }
                .build()?,
            )?;
            Ok((row, part, face))
        })
        .unwrap()
    });
    entries.sort_by_key(|(row, _, _)| row.id());
    let [(first, private, face), (second, _, other)] = entries;
    edit(&s, |d| {
        d.delete(face)?;
        d.delete(other)
    })
    .unwrap();
    let witness = || {
        edit(&s, |d| d.require_unbroken::<Resolve, _>(assembly))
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
        let usage = edit(&s, |d| {
            let assembly = d.insert(Model { revision: 7 })?;
            let target = d.named::<Faces>(w.root)?;
            d.insert(
                NewUsage {
                    assembly,
                    part: w.model,
                    target,
                }
                .build()?,
            )
        })
        .unwrap();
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
            edit(&s, |d| d.delete(w.root)).unwrap();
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
    let usage = edit(&s, |d| {
        let assembly = d.insert(Model { revision: 7 })?;
        let target = d.named::<Faces>(w.root)?;
        d.insert(
            NewUsage {
                assembly,
                part: w.model,
                target,
            }
            .build()?,
        )
    })
    .unwrap();
    w.split(&s);
    let fork = s.branches().create("other").unwrap();
    for (branch, face) in [(fork, w.left), (w.branch, w.right)] {
        s.branches().switch(branch).unwrap();
        edit(&s, |d| {
            let pick = d.named::<Faces>(face)?;
            d.set(usage, Usage::TARGET, pick)
        })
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
