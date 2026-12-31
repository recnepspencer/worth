//! Destination-wide obligations and owner-local repair.
use crate::suite::fixture::datums::*;
use crate::suite::one_job::SaveOnce;
use worth_query_decl::{Ability, NameStanding, Rights};
use worth_query_host::{Grant, GrantTarget, SnapshotRead, MAIN};
use worth_query_open::RamDisk;
use worth_query_ops::OpsReadExt;
use worth_query_ops::Picked;
use worth_query_ops::PinnedSnapshotOpsExt;

#[test]
fn clear_keeps_the_authored_birth_through_retirement_and_undo() {
    let home = open(&RamDisk::new());
    let (s, w) = drawing(&home);
    let pick = s.pin().unwrap().named::<Faces>(w.root).unwrap();
    let anchor = edit(
        &s,
        ReplaceDatumWithAnchor {
            datum: w.datum,
            model: w.model,
            target: pick,
        },
    )
    .unwrap();
    edit(&s, DeleteFace { face: w.root }).unwrap();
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
    let out = edit(
        &s,
        Edit {
            batch: PickOps {
                ops: vec![PickOp::SetupTwoAssemblies {
                    datum: w.datum,
                    model: w.model,
                    root: w.root,
                }],
            },
        },
    )
    .unwrap();
    let (one, two, simulation) = (out.models[0], out.models[1], out.models[2]);
    let (first, second) = (out.usages[0], out.usages[1]);
    let study = out.studies[0];
    assert!(edit(
        &s,
        Edit {
            batch: PickOps {
                ops: vec![PickOp::SetUsagePart {
                    usage: first,
                    part: two,
                }],
            },
        },
    )
    .is_err());
    let foreign = edit(
        &s,
        Edit {
            batch: PickOps {
                ops: vec![PickOp::InsertNamedFaceAndReturn {
                    model: two,
                    area: 10,
                }],
            },
        },
    )
    .unwrap()
    .targets[0];
    // Both standings are Live. The replacement still belongs to a different class.
    assert!(edit(
        &s,
        SetUsageTarget {
            usage: first,
            target: foreign,
            require_unbroken: None,
        },
    )
    .is_err());
    let inspect = || home.save::<Inspect>(&s.pin().unwrap(), first).unwrap();
    assert_eq!(inspect(), held_by(w.root));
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
    home.govern(|tx| {
        tx.grant(&Grant::deny(
            worth_query_host::grant_named(b"library"),
            s.principal(),
            Rights::of(&[Ability::Write]),
            GrantTarget::Entity(w.model.id()),
        ))
    })
    .unwrap();
    assert!(edit(
        &s,
        SetModelRevision {
            model: w.model,
            revision: 9,
        },
    )
    .is_err());
    let pin = s.pin().unwrap().program_part::<Geometry>();
    for (owner, row) in [(one, first), (two, second)] {
        let broken = pin.broken_references::<Resolve, _>(owner).unwrap();
        assert_eq!(broken.len(), 1);
        assert_eq!(broken[0].row, row.id());
        assert_eq!(broken[0].field, "target");
        assert_eq!(broken[0].standing, NameStanding::Choose);
        assert_eq!(
            edit(
                &s,
                RequireUnbrokenResolve {
                    owner,
                    via_part: true,
                },
            )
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
    s.preview(
        worth_query_host::Run::fresh(SetUsageTarget {
            usage: first,
            target: left,
            require_unbroken: None,
        }),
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
    edit(
        &s,
        SetUsageTarget {
            usage: first,
            target: left,
            require_unbroken: None,
        },
    )
    .unwrap();
    assert_eq!(inspect(), held_by(w.left));
    counts.push(count(false));
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(inspect(), 2);
    assert_eq!(count(false), 2);
    edit(
        &s,
        SetUsageTarget {
            usage: first,
            target: left,
            require_unbroken: None,
        },
    )
    .unwrap();
    assert_eq!(inspect(), held_by(w.left));
    // Both sides stay live. Only the authored pick changes, while the
    // previous resolution and standing would still be reusable.
    edit(
        &s,
        SetUsageTarget {
            usage: first,
            target: right,
            require_unbroken: None,
        },
    )
    .unwrap();
    assert_eq!(inspect(), held_by(w.right));
    edit(
        &s,
        SetUsageTarget {
            usage: first,
            target: left,
            require_unbroken: None,
        },
    )
    .unwrap();
    assert_eq!(inspect(), held_by(w.left));
    edit(
        &s,
        SetUsageTarget {
            usage: second,
            target: right,
            require_unbroken: Some(one),
        },
    )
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
    home.govern(|tx| {
        tx.revoke(
            GrantTarget::Entity(w.model.id()),
            worth_query_host::grant_named(b"library"),
        )
    })
    .unwrap();
    s.branches().switch(MAIN).unwrap();
    s.branches().merge_branch(w.branch, None, None).unwrap();
}

#[test]
#[ignore = "100,000 row reference index work bound"]
fn live_picks_are_absent_from_the_broken_postings() {
    let home = open(&RamDisk::new());
    let (s, w) = drawing(&home);
    let target = edit(
        &s,
        Edit {
            batch: PickOps {
                ops: vec![PickOp::InsertNamedFaceAndReturn {
                    model: w.model,
                    area: 7,
                }],
            },
        },
    )
    .unwrap()
    .targets[0];
    for _ in 0..100 {
        edit(
            &s,
            Edit {
                batch: PickOps {
                    ops: vec![PickOp::InsertDatumBatch {
                        model: w.model,
                        target,
                        count: 1000,
                    }],
                },
            },
        )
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
    let refused = edit(
        &s,
        Edit {
            batch: PickOps {
                ops: vec![
                    PickOp::RequireUnbrokenResolve {
                        owner: w.model,
                        via_part: false,
                    },
                    PickOp::DeleteFace { face: w.root },
                ],
            },
        },
    )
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
    let out = edit(
        &s,
        Edit {
            batch: PickOps {
                ops: vec![PickOp::SplitWithHiddenAnchor {
                    datum: w.datum,
                    model: w.model,
                    root: w.root,
                    parent_bytes: w.parent.id().to_bytes(),
                    left: w.left,
                }],
            },
        },
    )
    .unwrap();
    let (anchor, hidden) = (out.anchors[0], out.models[0]);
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
    home.govern(|tx| {
        tx.grant(&Grant::deny(
            worth_query_host::grant_named(b"hidden"),
            s.principal(),
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(hidden.id()),
        ))
    })
    .unwrap();
    assert!(matches!(
        s.pin().unwrap().picked(anchor, Anchor::TARGET).unwrap(),
        Picked::Withheld
    ));
    let refused = edit(
        &s,
        RequireUnbrokenResolve {
            owner: w.model,
            via_part: false,
        },
    )
    .unwrap_err();
    assert_eq!(refused.spec().gate_reason, Some("broken_reference"));
}

#[test]
fn a_prepared_release_tracks_an_initially_empty_owner_partition() {
    use worth_query_host::{PreparedPreview, Run};
    let home = open(&RamDisk::new());
    let (s, w) = drawing(&home);
    let other = edit(
        &s,
        Edit {
            batch: PickOps {
                ops: vec![PickOp::InsertModel { revision: 0 }],
            },
        },
    )
    .unwrap()
    .models[0];
    let (_, staged) = s
        .prepare_preview::<_, _>(
            Run::fresh(Edit {
                batch: PickOps {
                    ops: vec![
                        PickOp::RequireUnbrokenResolve {
                            owner: w.model,
                            via_part: false,
                        },
                        PickOp::SetModelRevision {
                            model: other,
                            revision: 9,
                        },
                    ],
                },
            }),
            |_, _| Ok(()),
        )
        .and_then(PreparedPreview::settled)
        .unwrap();
    w.split(&s);
    assert!(s.publish_preview(staged).is_err());
    assert_eq!(s.pin().unwrap().view(other).unwrap().revision, 0);
}

mod hidden_breaks;
