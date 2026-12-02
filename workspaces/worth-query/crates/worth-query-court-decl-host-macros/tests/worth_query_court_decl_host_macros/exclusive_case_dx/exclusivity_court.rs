//! Adversarial Memory + Directory courts for one-of mutual exclusivity.
use worth_query_host::facade::{
    branches::{
        BranchName, ConflictKind, ConflictSubject, MergeOutcome, PreviewOutcome, ViolatedRule,
    },
    primary_graph::WorthQueryApplicationAttemptDenialKind as Refusal,
};

use super::exclusivity::{
    ConflictMode, RawSiblingWrite, ReplaceCaseTwice, StageCreatedConflict, StageExistingConflict,
};
use super::kind::SetKind;
use super::program::{ANGLE, FREE, LENGTH};
use super::retirement::SetStyle;
use super::schema::*;
use super::{refused_write, Sketch, Store};

fn length(value: u64, label: &str) -> Kind {
    Kind::Length {
        value,
        label: label.to_owned(),
    }
}

fn dimension_kind(sketch: &Sketch, dimension: u64) -> Kind {
    sketch
        .session()
        .query(ReadDimension { dimension })
        .expect("read dimension")[0]
        .kind
        .clone()
}

fn note_style(sketch: &Sketch, note: u64) -> Option<Style> {
    sketch
        .session()
        .query(ReadNote { note })
        .expect("read note")[0]
        .style
        .clone()
}

#[test]
fn write_one_of_followed_by_raw_sibling_write_refuses_fail_closed() {
    for store in [Store::Memory, Store::Directory] {
        let sketch = Sketch::open_in(store, "exclusivity-conflict");

        // Created entity: write_one_of(CaseA) + raw view.write(CaseB) refuses
        // for both populated->populated, unit->populated and populated->unit.
        for (new_id, first, second) in [
            (101, length(10, "mm"), RawSiblingWrite::Angle),
            (102, Kind::Free, RawSiblingWrite::Angle),
            (103, Kind::Angle { degrees: 30 }, RawSiblingWrite::Free),
        ] {
            let denial = sketch
                .session()
                .run(StageCreatedConflict {
                    anchor: LENGTH,
                    new_id,
                    first,
                    second,
                })
                .expect_err("raw sibling case write on created entity must refuse");
            assert_eq!(
                refused_write(&denial).kind(),
                Refusal::ConflictingEffectStep
            );
            assert!(
                sketch
                    .session()
                    .query(ReadDimension { dimension: new_id })
                    .is_err(),
                "refused created entity {new_id} must not commit"
            );
        }

        // Existing entity: write_one_of(CaseA) + raw view.write(CaseB) refuses,
        // leaving committed state intact.
        let denial = sketch
            .session()
            .run(StageExistingConflict {
                dimension: LENGTH,
                mode: ConflictMode::WriteOneOfThenRawWrite,
                first: Kind::Angle { degrees: 25 },
                second: RawSiblingWrite::Length,
            })
            .expect_err("write_one_of + raw sibling write on existing entity must refuse");
        assert_eq!(
            refused_write(&denial).kind(),
            Refusal::ConflictingEffectStep
        );
        assert_eq!(dimension_kind(&sketch, LENGTH), length(40, "mm"));

        // Existing entity: raw view.write(sibling) directly against held case refuses.
        let denial = sketch
            .session()
            .run(StageExistingConflict {
                dimension: LENGTH,
                mode: ConflictMode::RawSiblingWriteOnly,
                first: Kind::Free,
                second: RawSiblingWrite::Angle,
            })
            .expect_err("raw sibling write against held case must refuse");
        assert_eq!(
            refused_write(&denial).kind(),
            Refusal::ConflictingEffectStep
        );
        assert_eq!(dimension_kind(&sketch, LENGTH), length(40, "mm"));

        // Existing entity: write_one_of(Angle) + apply_edit(Length) refuses fail-closed
        // because write_one_of already staged RemoveAspect(Length).
        let denial = sketch
            .session()
            .run(StageExistingConflict {
                dimension: LENGTH,
                mode: ConflictMode::WriteOneOfThenSiblingEdit,
                first: Kind::Angle { degrees: 25 },
                second: RawSiblingWrite::Length,
            })
            .expect_err("apply_edit on sibling case cleared by write_one_of must refuse");
        assert_eq!(
            refused_write(&denial).kind(),
            Refusal::ConflictingEffectStep
        );
        assert_eq!(dimension_kind(&sketch, LENGTH), length(40, "mm"));

        let sketch = sketch.reopen();
        assert_eq!(dimension_kind(&sketch, LENGTH), length(40, "mm"));
        assert_eq!(dimension_kind(&sketch, ANGLE), Kind::Angle { degrees: 90 });
        assert_eq!(dimension_kind(&sketch, FREE), Kind::Free);
    }
}

#[test]
fn write_one_of_followed_by_write_one_of_cleanly_replaces_active_case() {
    for store in [Store::Memory, Store::Directory] {
        let sketch = Sketch::open_in(store, "exclusivity-replace");

        // Created entity: write_one_of(Length) -> write_one_of(Angle) commits Angle only.
        sketch
            .session()
            .run(ReplaceCaseTwice {
                dimension: LENGTH,
                create_id: Some(201),
                first: length(15, "cm"),
                second: Kind::Angle { degrees: 60 },
            })
            .expect("repeated write_one_of on created entity succeeds");
        assert_eq!(dimension_kind(&sketch, 201), Kind::Angle { degrees: 60 });

        // Existing entity: write_one_of(Free) -> write_one_of(Angle) in one candidate.
        sketch
            .session()
            .run(ReplaceCaseTwice {
                dimension: LENGTH,
                create_id: None,
                first: Kind::Free,
                second: Kind::Angle { degrees: 120 },
            })
            .expect("repeated write_one_of on existing entity succeeds");
        assert_eq!(
            dimension_kind(&sketch, LENGTH),
            Kind::Angle { degrees: 120 }
        );

        // Existing entity: write_one_of(Angle) -> write_one_of(Free) in one candidate.
        sketch
            .session()
            .run(ReplaceCaseTwice {
                dimension: ANGLE,
                create_id: None,
                first: length(9, "m"),
                second: Kind::Free,
            })
            .expect("repeated write_one_of ending on unit case succeeds");
        assert_eq!(dimension_kind(&sketch, ANGLE), Kind::Free);

        let sketch = sketch.reopen();
        assert_eq!(dimension_kind(&sketch, 201), Kind::Angle { degrees: 60 });
        assert_eq!(
            dimension_kind(&sketch, LENGTH),
            Kind::Angle { degrees: 120 }
        );
        assert_eq!(dimension_kind(&sketch, ANGLE), Kind::Free);
    }
}

#[test]
fn merging_branches_switching_to_different_cases_refuses_fail_closed() {
    for store in [Store::Memory, Store::Directory] {
        let sketch = Sketch::open_in(store, "exclusivity-merge");
        {
            let session = sketch.session();
            let main = session.branch();
            let branches = session.branches();
            let base = branches.observe(main).unwrap();
            let side = branches
                .create_branch(
                    main,
                    &BranchName::new("case-divergence").unwrap(),
                    base.revision(),
                )
                .unwrap()
                .branch();

            // Required group: base holds Free; main switches to Length, side switches to Angle.
            sketch
                .session()
                .run(SetKind {
                    dimension: FREE,
                    kind: length(12, "mm"),
                })
                .unwrap();
            sketch
                .session()
                .on_branch(side)
                .run(SetKind {
                    dimension: FREE,
                    kind: Kind::Angle { degrees: 45 },
                })
                .unwrap();

            let PreviewOutcome::Preview(preview) = branches.preview_merge(main, side).unwrap()
            else {
                panic!("divergent one-of case switches must produce a conflicted preview");
            };
            assert!(
                preview.conflicts().iter().any(|conflict| {
                    conflict.kind() == ConflictKind::PostMergeInvariant
                        && *conflict.subject()
                            == ConflictSubject::Invariant {
                                rule: ViolatedRule::Schema,
                            }
                }),
                "expected PostMergeInvariant(Schema) refusal, got {:?}",
                preview.conflicts()
            );
            let review = preview.review().expect("owner can review conflicted merge");
            let outcome = branches.merge(main, side, review).unwrap();
            assert!(
                matches!(outcome, MergeOutcome::Conflicted(_)),
                "divergent one-of branch merge must refuse fail-closed: {outcome:?}"
            );
            assert_eq!(dimension_kind(&sketch, FREE), length(12, "mm"));
        }

        // Optional group: base Note(LENGTH) has style = None; main sets Plain, side sets Bold.
        {
            let session = sketch.session();
            let main = session.branch();
            let branches = session.branches();
            let base = branches.observe(main).unwrap();
            let side = branches
                .create_branch(
                    main,
                    &BranchName::new("optional-case-divergence").unwrap(),
                    base.revision(),
                )
                .unwrap()
                .branch();

            sketch
                .session()
                .run(SetStyle {
                    note: LENGTH,
                    style: Style::Plain,
                })
                .unwrap();
            sketch
                .session()
                .on_branch(side)
                .run(SetStyle {
                    note: LENGTH,
                    style: Style::Bold { weight: 5 },
                })
                .unwrap();

            let PreviewOutcome::Preview(preview) = branches.preview_merge(main, side).unwrap()
            else {
                panic!("divergent optional one-of writes must produce a conflicted preview");
            };
            assert!(
                preview.conflicts().iter().any(|conflict| {
                    conflict.kind() == ConflictKind::PostMergeInvariant
                        && *conflict.subject()
                            == ConflictSubject::Invariant {
                                rule: ViolatedRule::Schema,
                            }
                }),
                "expected PostMergeInvariant(Schema) refusal for optional group, got {:?}",
                preview.conflicts()
            );
            let review = preview.review().expect("owner can review optional merge");
            let outcome = branches.merge(main, side, review).unwrap();
            assert!(
                matches!(outcome, MergeOutcome::Conflicted(_)),
                "divergent optional one-of branch merge must refuse fail-closed: {outcome:?}"
            );
            assert_eq!(note_style(&sketch, LENGTH), Some(Style::Plain));
        }

        let sketch = sketch.reopen();
        assert_eq!(dimension_kind(&sketch, FREE), length(12, "mm"));
        assert_eq!(note_style(&sketch, LENGTH), Some(Style::Plain));
    }
}
