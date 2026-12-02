//! Memory + Directory courts for retiring entities holding populated and unit one-of cases.
use worth_foundational::facade::AspectValue;
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationRequestQueryDenial,
    primary_graph::WorthQueryKeyedEntityRefusal,
};

use super::program::{ANGLE, FREE, LENGTH};
use super::retirement::{RemovePlainStyle, RetireDimension};
use super::schema::*;
use super::{Sketch, Store};

fn assert_absent_dimension(sketch: &Sketch, dimension: u64) {
    let denial = sketch
        .session()
        .query(ReadDimension { dimension })
        .expect_err("retired dimension must not resolve");
    assert!(
        matches!(
            denial,
            WorthQueryApplicationRequestQueryDenial::ScopeResolution(_)
        ),
        "expected ScopeResolution for retired dimension {dimension}, got {denial:?}"
    );
}

fn assert_absent_note(sketch: &Sketch, note: u64) {
    let denial = sketch
        .session()
        .query(ReadNote { note })
        .expect_err("retired note must not resolve");
    let WorthQueryApplicationRequestQueryDenial::ScopeResolution(denial) = denial else {
        panic!("expected ScopeResolution for retired note {note}, got {denial:?}");
    };
    assert_eq!(
        denial.keyed_entity(),
        Some(&WorthQueryKeyedEntityRefusal::not_found(
            "Note",
            "Id",
            Some(AspectValue::UInt64(note)),
        ))
    );
}

#[test]
fn retiring_entities_holding_populated_and_unit_one_of_cases_succeeds() {
    for store in [Store::Memory, Store::Directory] {
        let sketch = Sketch::open_in(store, "retire-unit-and-populated");

        // Remove an optional unit case directly (Style::Plain on Note(FREE)).
        assert_eq!(
            sketch.session().query(ReadNote { note: FREE }).unwrap()[0].style,
            Some(Style::Plain)
        );
        sketch
            .session()
            .run(RemovePlainStyle { note: FREE })
            .expect("removing an optional unit one-of case succeeds");
        assert_eq!(
            sketch.session().query(ReadNote { note: FREE }).unwrap()[0].style,
            None
        );

        // Retire a Dimension holding a required unit case (Kind::Free) and its Note.
        sketch
            .session()
            .run(RetireDimension { dimension: FREE })
            .expect("retiring an entity holding an empty-field unit one-of case succeeds");
        assert_absent_dimension(&sketch, FREE);
        assert_absent_note(&sketch, FREE);

        // Retire a Dimension holding a populated case (Kind::Angle) and its Note holding a
        // populated optional case (Style::Bold).
        sketch
            .session()
            .run(RetireDimension { dimension: ANGLE })
            .expect("retiring entities holding populated one-of cases succeeds");
        assert_absent_dimension(&sketch, ANGLE);
        assert_absent_note(&sketch, ANGLE);

        // Surviving entity remains intact across reopen.
        let sketch = sketch.reopen();
        assert_absent_dimension(&sketch, FREE);
        assert_absent_note(&sketch, FREE);
        assert_absent_dimension(&sketch, ANGLE);
        assert_absent_note(&sketch, ANGLE);
        let remaining = sketch
            .session()
            .query(ReadDimension { dimension: LENGTH })
            .expect("surviving dimension stays readable after reopen");
        assert_eq!(
            remaining[0].kind,
            Kind::Length {
                value: 40,
                label: "mm".to_owned(),
            }
        );
        assert_eq!(
            sketch.session().query(ReadNote { note: LENGTH }).unwrap()[0].id,
            LENGTH
        );
    }
}

#[test]
fn retiring_entity_with_live_optional_unit_one_of_case_succeeds() {
    for store in [Store::Memory, Store::Directory] {
        let sketch = Sketch::open_in(store, "retire-live-optional-unit");

        // Confirm Note(FREE) holds a live optional unit case (Style::Plain) prior to retirement.
        assert_eq!(
            sketch.session().query(ReadNote { note: FREE }).unwrap()[0].style,
            Some(Style::Plain)
        );

        // FREE holds BOTH required unit Kind::Free AND optional unit Style::Plain simultaneously.
        sketch
            .session()
            .run(RetireDimension { dimension: FREE })
            .expect("retiring entities holding required + optional unit cases succeeds");
        assert_absent_dimension(&sketch, FREE);
        assert_absent_note(&sketch, FREE);

        let sketch = sketch.reopen();
        assert_absent_dimension(&sketch, FREE);
        assert_absent_note(&sketch, FREE);
        assert_eq!(
            sketch
                .session()
                .query(ReadDimension { dimension: LENGTH })
                .unwrap()[0]
                .kind,
            Kind::Length {
                value: 40,
                label: "mm".to_owned(),
            }
        );
        assert_eq!(
            sketch.session().query(ReadNote { note: LENGTH }).unwrap()[0].id,
            LENGTH
        );
    }
}
