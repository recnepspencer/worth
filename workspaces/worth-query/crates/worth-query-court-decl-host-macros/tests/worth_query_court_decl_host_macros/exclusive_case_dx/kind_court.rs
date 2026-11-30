//! One exclusive value switches cases atomically, edits only the case it
//! holds, and projects as the enum its records declare.
use worth_query_host::facade::primary_graph::{
    FragmentDenial, WorthQueryApplicationAttemptDenialKind as Refusal,
};

use super::kind::{EditLength, SetKind, SetKindKeepingAngle};
use super::program::{ANGLE, LENGTH};
use super::schema::*;
use super::{fragment_denial, refused_write, Sketch};

fn length(value: u64, label: &str) -> Kind {
    Kind::Length {
        value,
        label: label.to_owned(),
    }
}

fn dimension(sketch: &Sketch, dimension: u64) -> DimensionView {
    let mut rows = sketch
        .session()
        .query(ReadDimension { dimension })
        .expect("the owner reads the dimension");
    assert_eq!(rows.len(), 1);
    rows.remove(0)
}

#[test]
fn switching_through_a_unit_case_and_back_leaves_exactly_the_written_case() {
    let sketch = Sketch::open();
    assert_eq!(dimension(&sketch, LENGTH).kind, length(40, "mm"));
    // The projection refuses a second active case, so each read also proves
    // that no sibling survived the switch.
    for kind in [
        Kind::Free,
        length(12, "in"),
        Kind::Angle { degrees: 30 },
        Kind::Free,
        length(5, "mm"),
        length(6, "mm"),
    ] {
        sketch
            .session()
            .run(SetKind {
                dimension: LENGTH,
                kind: kind.clone(),
            })
            .expect("writes_one_of admits every case");
        assert_eq!(dimension(&sketch, LENGTH).kind, kind);
    }
    assert_eq!(dimension(&sketch, ANGLE).kind, Kind::Angle { degrees: 90 });
}

#[test]
fn a_switch_refuses_while_any_sibling_may_not_be_removed() {
    let sketch = Sketch::open();
    // Angle is not the active case: the operation must still be able to clear
    // it, because the group is cleared as a unit.
    for kind in [Kind::Free, length(12, "in")] {
        let denial = sketch
            .session()
            .run(SetKindKeepingAngle {
                dimension: LENGTH,
                kind,
            })
            .expect_err("the operation does not cover the whole group");
        assert_eq!(refused_write(&denial).kind(), Refusal::UndeclaredEffect);
        assert_eq!(dimension(&sketch, LENGTH).kind, length(40, "mm"));
    }
}

#[test]
fn an_edit_revises_the_held_case_and_never_opens_another() {
    let sketch = Sketch::open();
    let edit = |dimension, value| sketch.session().run(EditLength { dimension, value });

    edit(LENGTH, 41).expect("the dimension holds a length");
    assert_eq!(dimension(&sketch, LENGTH).kind, length(41, "mm"));

    let denial = edit(ANGLE, 41).expect_err("the dimension holds an angle");
    assert!(
        matches!(
            fragment_denial(&denial),
            FragmentDenial::MissingAspect { .. }
        ),
        "{denial:?}"
    );
    assert_eq!(dimension(&sketch, ANGLE).kind, Kind::Angle { degrees: 90 });
}

#[test]
fn an_optional_one_of_projects_its_active_case_or_none() {
    let sketch = Sketch::open();
    let style = |id| {
        let rows = sketch.session().query(ReadNote { note: id }).unwrap();
        rows[0].style.clone()
    };
    assert_eq!(style(LENGTH), None);
    assert_eq!(style(ANGLE), Some(Style::Bold { weight: 7 }));
    assert_eq!(dimension(&sketch, ANGLE).notes[0].style, style(ANGLE));
}
