//! A seeded one-of is the value every later reader sees, whichever case it
//! holds, and the next write replaces it like any other.
use super::kind::{InspectKind, SetKind};
use super::program::{ANGLE, FREE, LENGTH};
use super::schema::*;
use super::{Sketch, Store};

fn length(value: u64, label: &str) -> Kind {
    Kind::Length {
        value,
        label: label.to_owned(),
    }
}

/// The dimension's kind, where its query and a handler's fragment view agree.
fn kind(sketch: &Sketch, dimension: u64) -> Kind {
    let inspected = sketch
        .session()
        .run(InspectKind { dimension })
        .expect("the owner inspects the dimension")
        .into_result();
    let rows = sketch.session().query(ReadDimension { dimension });
    assert_eq!(rows.unwrap()[0].kind, inspected);
    inspected
}

fn style(sketch: &Sketch, note: u64) -> Option<Style> {
    sketch.session().query(ReadNote { note }).unwrap()[0]
        .style
        .clone()
}

fn assert_seeded(sketch: &Sketch, store: Store) {
    assert_eq!(kind(sketch, FREE), Kind::Free, "{store:?}");
    assert_eq!(kind(sketch, LENGTH), length(40, "mm"), "{store:?}");
    assert_eq!(style(sketch, FREE), Some(Style::Plain), "{store:?}");
    // Cases seeded one column at a time, and none at all.
    let angle = Kind::Angle { degrees: 90 };
    assert_eq!(kind(sketch, ANGLE), angle, "{store:?}");
    assert_eq!(style(sketch, LENGTH), None, "{store:?}");
}

#[test]
fn a_seeded_unit_or_payload_case_reads_back_on_either_store() {
    for store in [Store::Memory, Store::Directory] {
        let sketch = Sketch::open_in(store, "seeded-cases");
        assert_seeded(&sketch, store);
        assert_seeded(&sketch.reopen(), store);
    }
}

#[test]
fn a_write_replaces_a_seeded_case_and_leaves_no_sibling() {
    for store in [Store::Memory, Store::Directory] {
        let sketch = Sketch::open_in(store, "seeded-switch").reopen();
        let switched = [
            (FREE, length(12, "in")),
            (LENGTH, Kind::Free),
            (ANGLE, length(5, "mm")),
        ];
        for (dimension, kind) in switched.clone() {
            sketch
                .session()
                .run(SetKind { dimension, kind })
                .expect("the seeded case is replaced");
        }
        // The projection refuses a second active case, so a surviving seeded
        // marker would not read as the written kind.
        let sketch = sketch.reopen();
        for (dimension, written) in switched {
            assert_eq!(kind(&sketch, dimension), written, "{store:?}");
        }
    }
}
