//! Case-subset one-of projections declare only selected cases and project others as None.
use worth_query_decl::facade::{
    application_query::ApplicationQueryOneOfRef, worth_query_one_of_cases,
    worth_query_portable_type,
};

use super::kind::SetKind;
use super::program::{ANGLE, FREE, LENGTH};
use super::schema::*;
use super::{Sketch, Store};

struct HandwrittenKindSlot;
worth_query_portable_type!(HandwrittenKindSlot => "exclusive-case.dx.v1.handwritten-kind-slot");

fn read_numeric(sketch: &Sketch, dimension: u64) -> NumericDimensionView {
    let mut rows = sketch
        .session()
        .query(ReadNumericDimension { dimension })
        .expect("subset query succeeds");
    assert_eq!(rows.len(), 1);
    rows.remove(0)
}

#[test]
fn handwritten_optional_cases_selects_the_same_verified_subset() {
    let derived: Vec<_> = NumericDimensionView::kind::<ReadNumericDimensionQuery>()
        .columns(None)
        .expect("derived subset columns resolve")
        .into_iter()
        .map(|column| column.case())
        .collect();
    let handwritten = ApplicationQueryOneOfRef::<
        ReadNumericDimensionQuery,
        HandwrittenKindSlot,
        SketchSchema,
        KindCases,
        _,
    >::optional_cases(
        "kind",
        worth_query_one_of_cases!(KindCases => kind_cases::LengthAspect, kind_cases::AngleAspect),
    );
    let handwritten_cases: Vec<_> = handwritten
        .columns(None)
        .expect("handwritten subset columns resolve")
        .into_iter()
        .map(|column| column.case())
        .collect();
    assert_eq!(handwritten_cases, derived);
}

#[test]
fn one_of_case_subset_declares_only_selected_cases_and_projects_others_as_none() {
    // Declared result shape contains only Length and Angle columns — never Free's presence column.
    let selector = NumericDimensionView::kind::<ReadNumericDimensionQuery>();
    let columns = selector.columns(None).expect("subset columns resolve");
    let cases: Vec<_> = columns.iter().map(|column| column.case()).collect();
    assert!(cases.contains(&"Length"), "{cases:?}");
    assert!(cases.contains(&"Angle"), "{cases:?}");
    assert!(
        !cases.contains(&"Free"),
        "unselected case leaked: {cases:?}"
    );

    for store in [Store::Memory, Store::Directory] {
        let sketch = Sketch::open_in(store, "case-subset");
        assert_eq!(
            read_numeric(&sketch, LENGTH).kind,
            Some(Kind::Length {
                value: 40,
                label: "mm".to_owned(),
            })
        );
        assert_eq!(
            read_numeric(&sketch, ANGLE).kind,
            Some(Kind::Angle { degrees: 90 })
        );
        // FREE holds an unselected case -> projects cleanly as None.
        assert_eq!(read_numeric(&sketch, FREE).kind, None);

        // Switching FREE into a selected case and back updates the subset projection.
        sketch
            .session()
            .run(SetKind {
                dimension: FREE,
                kind: Kind::Angle { degrees: 15 },
            })
            .unwrap();
        assert_eq!(
            read_numeric(&sketch, FREE).kind,
            Some(Kind::Angle { degrees: 15 })
        );

        let sketch = sketch.reopen();
        assert_eq!(
            read_numeric(&sketch, FREE).kind,
            Some(Kind::Angle { degrees: 15 })
        );

        sketch
            .session()
            .run(SetKind {
                dimension: FREE,
                kind: Kind::Free,
            })
            .unwrap();
        assert_eq!(read_numeric(&sketch, FREE).kind, None);
    }
}
