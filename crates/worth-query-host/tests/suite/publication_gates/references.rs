//! Destination-wide obligations and owner-local repair.
use crate::suite::fixture::datums::*;
use crate::suite::one_job::PersistOnce;
use worth_query_decl::NameStanding;
use worth_query_host::{
    Ability, Grant, GrantTarget, Picked, RamDisk, Reading, Rights, SnapshotRead, MAIN,
};

#[test]
fn clear_keeps_the_authored_birth_through_retirement_and_undo() {
    let home = open(&RamDisk::new());
    let (s, w) = drawing(&home);
    let pick = s.pin().unwrap().named::<Faces>(w.root).unwrap();
    let anchor = edit(&s, |d| {
        d.delete(w.datum)?;
        d.insert(
            NewAnchor {
                model: w.model,
                target: Some(pick),
            }
            .build()?,
        )
    })
    .unwrap();
    edit(&s, |d| d.delete(w.root)).unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.view(anchor).unwrap().target, Some(pick));
    assert_eq!(pin.view(anchor).unwrap().state, Some(NameStanding::Retired));
    assert!(matches!(
        pin.picked(anchor, Anchor::TARGET).unwrap(),
        Picked::Cleared
    ));
    assert!(pin
        .broken_references::<Resolve, _>(w.model)
        .unwrap()
        .is_empty());
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert!(
        matches!(s.pin().unwrap().picked(anchor, Anchor::TARGET).unwrap(), Picked::Holder(id) if id == w.root)
    );
    w.split(&s);
    assert!(matches!(
        s.pin().unwrap().picked(anchor, Anchor::TARGET).unwrap(),
        Picked::Cleared
    ));
    s.branches().switch(MAIN).unwrap();
    s.branches().merge_branch(w.branch, None, None).unwrap();
}

#[test]
fn two_assemblies_repair_a_read_only_part_independently_and_study_debt_stays_local() {
    let home = open(&RamDisk::new());
    let (s, w) = drawing(&home);
    let (one, two, first, second, study, simulation) = edit(&s, |d| {
        d.delete(w.datum)?;
        let target = d.part::<Geometry>().named::<Faces>(w.root)?;
        let simulation = d.insert(Model { revision: 3 })?;
        let study = d.insert(
            NewStudy {
                model: simulation,
                part: w.model,
                target,
            }
            .build()?,
        )?;
        let one = d.insert(Model { revision: 1 })?;
        let two = d.insert(Model { revision: 2 })?;
        let first = d.insert(
            NewUsage {
                assembly: one,
                part: w.model,
                target,
            }
            .build()?,
        )?;
        let second = d.insert(
            NewUsage {
                assembly: two,
                part: w.model,
                target,
            }
            .build()?,
        )?;
        Ok((one, two, first, second, study, simulation))
    })
    .unwrap();
    assert!(edit(&s, |d| d.set(first, Usage::PART, two)).is_err());
    let foreign = edit(&s, |d| {
        let other = d.insert(Face {
            model: two,
            area: 10,
        })?;
        d.name_entity(other, "pick.faces", b"other-owner")?;
        d.named::<Faces>(other)
    })
    .unwrap();
    // Both standings are Live. The replacement still belongs to a different class.
    assert!(edit(&s, |d| d.set(first, Usage::TARGET, foreign)).is_err());
    let inspect = || {
        let pin = s.pin().unwrap();
        let ids = [first.id()];
        let reading = Reading::for_rows(b"first", &ids).with_dynamic_reads();
        home.save::<Inspect>(&pin, reading, |r, _| {
            Ok(match r.part::<Geometry>().picked(first, Usage::TARGET)? {
                Picked::Holder(id) if id == w.root => 1,
                Picked::Choose(pieces) if pieces.len() == 2 => 2,
                Picked::Holder(id) if id == w.left => 3,
                Picked::Holder(id) if id == w.right => 4,
                Picked::Holder(_)
                | Picked::Choose(_)
                | Picked::Gone
                | Picked::Cleared
                | Picked::Withheld => 0,
            })
        })
        .unwrap()
    };
    assert_eq!(inspect(), 1);
    w.split(&s);
    assert_eq!(inspect(), 2);
    let count = |study: bool| {
        let pin = s.pin().unwrap();
        [one, two, simulation, w.model]
            .into_iter()
            .map(|owner| {
                let list = if study {
                    pin.broken_references::<StudyReferences, _>(owner)
                } else {
                    pin.broken_references::<Resolve, _>(owner)
                };
                u64::try_from(list.unwrap().len()).unwrap()
            })
            .sum::<u64>()
    };
    let mut counts = vec![count(false), count(true)];
    let governance = home.governance();
    governance
        .grant(&Grant::deny(
            governance.grant_id(b"library"),
            s.principal(),
            Rights::of(&[Ability::Write]),
            GrantTarget::Entity(w.model.id()),
        ))
        .unwrap();
    assert!(edit(&s, |d| d.set(w.model, Model::REVISION, 9)).is_err());
    let pin = s.pin().unwrap().program_part::<Geometry>();
    for (owner, row) in [(one, first), (two, second)] {
        let broken = pin.broken_references::<Resolve, _>(owner).unwrap();
        assert_eq!(broken.len(), 1);
        assert_eq!(broken[0].row, row.id());
        assert_eq!(broken[0].field, "target");
        assert_eq!(broken[0].standing, NameStanding::Choose);
        assert_eq!(
            edit(&s, |d| d
                .part::<Geometry>()
                .require_unbroken::<Resolve, _>(owner))
            .unwrap_err()
            .spec()
            .gate_subject,
            Some(row.id())
        );
    }
    assert!(pin
        .broken_references::<Resolve, _>(w.model)
        .unwrap()
        .is_empty());
    assert_eq!(
        pin.broken_references::<StudyReferences, _>(simulation)
            .unwrap()[0]
            .row,
        study.id()
    );
    let left = pin.named::<Faces>(w.left).unwrap();
    let right = pin.named::<Faces>(w.right).unwrap();
    s.preview_act::<Edit, _, _>(
        s.principal(),
        None,
        |d| d.set(first, Usage::TARGET, left),
        |_, v| {
            let v = v.part::<Geometry>();
            assert!(matches!(v.picked(first,Usage::TARGET)?,Picked::Holder(id) if id == w.left));
            assert!(v.broken_references::<Resolve, _>(one)?.is_empty());
            assert_eq!(v.broken_references::<Resolve, _>(two)?.len(), 1);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(inspect(), 2);
    edit(&s, |d| d.set(first, Usage::TARGET, left)).unwrap();
    assert_eq!(inspect(), 3);
    counts.push(count(false));
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(inspect(), 2);
    assert_eq!(count(false), 2);
    edit(&s, |d| d.set(first, Usage::TARGET, left)).unwrap();
    assert_eq!(inspect(), 3);
    // Both sides stay live. Only the authored pick changes, while the
    // previous resolution and standing would still be reusable.
    edit(&s, |d| d.set(first, Usage::TARGET, right)).unwrap();
    assert_eq!(inspect(), 4);
    edit(&s, |d| d.set(first, Usage::TARGET, left)).unwrap();
    assert_eq!(inspect(), 3);
    edit(&s, |d| {
        d.require_unbroken::<Resolve, _>(one)?;
        d.set(second, Usage::TARGET, right)
    })
    .unwrap();
    assert!(
        matches!(s.pin().unwrap().picked(second, Usage::TARGET).unwrap(), Picked::Holder(id) if id == w.right)
    );
    counts.push(count(false));
    use crate::suite::lean_vectors::{definition, numbers};
    let lean =
        include_str!("../../../../../proofs/lean/composition/reference_cohort/StandingGate.lean");
    assert_eq!(counts, numbers(definition(lean, "standingGateVector")));
    // Publishing the earlier library split itself requires library write.
    governance
        .revoke(
            GrantTarget::Entity(w.model.id()),
            governance.grant_id(b"library"),
        )
        .unwrap();
    s.branches().switch(MAIN).unwrap();
    s.branches().merge_branch(w.branch, None, None).unwrap();
}

#[test]
#[ignore = "100,000 row reference index work bound"]
fn live_picks_are_absent_from_the_broken_postings() {
    let home = open(&RamDisk::new());
    let (s, w) = drawing(&home);
    let target = edit(&s, |d| {
        let other = d.insert(Face {
            model: w.model,
            area: 7,
        })?;
        d.name_entity(other, "pick.faces", b"other")?;
        d.named::<Faces>(other)
    })
    .unwrap();
    for _ in 0..100 {
        edit(&s, |d| {
            for _ in 0..1000 {
                d.insert(
                    NewDatum {
                        model: w.model,
                        target,
                    }
                    .build()?,
                )?;
            }
            Ok(())
        })
        .unwrap();
    }
    w.split(&s);
    let pin = s.pin().unwrap();
    let before = pin.aspects_read().unwrap();
    let broken = pin.broken_references::<Resolve, _>(w.model).unwrap();
    assert_eq!(broken.len(), 1);
    assert_eq!(broken[0].row, w.datum.id());
    assert!(pin.aspects_read().unwrap() - before <= 4);
}

#[test]
fn scoped_release_rechecks_a_break_created_in_its_own_action() {
    let home = open(&RamDisk::new());
    let (s, w) = drawing(&home);
    let before = s.pin().unwrap().commit();
    let refused = edit(&s, |d| {
        d.require_unbroken::<Resolve, _>(w.model)?;
        d.delete(w.root)
    })
    .unwrap_err();
    assert_eq!(
        refused.spec().gate_reason,
        Some("broken_reference"),
        "{refused:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), before);
}

#[test]
fn withheld_side_prevents_clear_and_blocks_release() {
    let home = open(&RamDisk::new());
    let (s, w) = drawing(&home);
    let (anchor, hidden) = edit(&s, |d| {
        d.delete(w.datum)?;
        let target = Some(d.named::<Faces>(w.root)?);
        let anchor = d.insert(
            NewAnchor {
                model: w.model,
                target,
            }
            .build()?,
        )?;
        let other = d.insert(Model { revision: 2 })?;
        let hidden = d.insert(Face {
            model: other,
            area: 1,
        })?;
        d.split_entity::<Faces, _>(
            w.parent,
            Role::Side,
            &[(Side { index: 1 }, w.left), (Side { index: 2 }, hidden)],
        )?;
        Ok((anchor, other))
    })
    .unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(
        pin.view(anchor).unwrap().state,
        Some(NameStanding::Unresolved)
    );
    assert!(matches!(
        pin.picked(anchor, Anchor::TARGET).unwrap(),
        Picked::Withheld
    ));
    assert_eq!(
        pin.broken_references::<Resolve, _>(w.model).unwrap()[0].row,
        anchor.id()
    );
    let gov = home.governance();
    gov.grant(&Grant::deny(
        gov.grant_id(b"hidden"),
        s.principal(),
        Rights::of(&[Ability::Read]),
        GrantTarget::Entity(hidden.id()),
    ))
    .unwrap();
    assert!(matches!(
        s.pin().unwrap().picked(anchor, Anchor::TARGET).unwrap(),
        Picked::Withheld
    ));
    let refused = edit(&s, |d| d.require_unbroken::<Resolve, _>(w.model)).unwrap_err();
    assert_eq!(refused.spec().gate_reason, Some("broken_reference"));
}

#[test]
fn a_prepared_release_tracks_an_initially_empty_owner_partition() {
    use worth_query_host::{PreparedPreview, Run};
    let home = open(&RamDisk::new());
    let (s, w) = drawing(&home);
    let other = edit(&s, |d| d.insert(Model { revision: 0 })).unwrap();
    let (_, staged) = s
        .prepare_preview::<Edit, _, _>(
            Run::Fresh,
            s.principal(),
            None,
            |d| {
                d.require_unbroken::<Resolve, _>(w.model)?;
                d.set(other, Model::REVISION, 9)
            },
            |_, _| Ok(()),
        )
        .and_then(PreparedPreview::settled)
        .unwrap();
    w.split(&s);
    assert!(s.publish_preview(staged).is_err());
    assert_eq!(s.pin().unwrap().view(other).unwrap().revision, 0);
}

#[test]
fn hidden_library_breaks_have_one_denial_and_no_disclosed_work_or_witness() {
    fn observe(copies: usize) -> (String, u64) {
        let home = open(&RamDisk::new());
        let (s, w) = drawing(&home);
        let gov = home.governance();
        let part = GrantTarget::Entity(w.model.id());
        let deny = |label, ability| {
            gov.grant(&Grant::deny(
                gov.grant_id(label),
                s.principal(),
                Rights::of(&[ability]),
                part,
            ))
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
        gov.revoke(part, gov.grant_id(b"read-only")).unwrap();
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
    let gov = home.governance();
    gov.grant(&Grant::deny(
        gov.grant_id(b"private"),
        s.principal(),
        Rights::of(&[Ability::Read]),
        GrantTarget::Entity(private.id()),
    ))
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
        let gov = home.governance();
        gov.grant(&Grant::deny(
            gov.grant_id(b"hidden"),
            who,
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(w.model.id()),
        ))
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
    let review = branches.review(fork).unwrap();
    let conflict = review
        .field_conflicts()
        .iter()
        .find(|c| c.is(Usage::TARGET) == Some(usage))
        .unwrap();
    let mut choices = review.clone();
    choices.choose(conflict, Side::Source).unwrap();
    branches.save_merge_review_choices(&choices).unwrap();
    assert!(branches.resume_merge_review(fork).unwrap().is_some());
    let gov = home.governance();
    gov.grant(&Grant::deny(
        gov.grant_id(b"hidden"),
        s.principal(),
        Rights::of(&[Ability::Read]),
        GrantTarget::Entity(w.model.id()),
    ))
    .unwrap();
    assert!(branches.resume_merge_review(fork).unwrap().is_none());
    assert!(branches.save_merge_review_choices(&choices).is_err());
}
