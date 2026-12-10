//! Spatial and `each` indexes answer on their own maintained keys: a
//! spatial probe returns exactly the boxes that meet the area (the grid's
//! wider candidates are narrowed by the exact test), an `each` probe the
//! rows holding an element, and neither discloses a box its reader may
//! not see.

use std::collections::BTreeSet;

use worth_query_decl::SpatialBox;
use worth_query_host::{Acted, Probe, Run, Session, Value};

use super::fixture::{
    editor_home, principal, text, Cad, Edit, Region, RegionsByArea, RegionsByTag, VIEWER,
};

fn region(session: &Session<Cad>, name: &str, (min, max): ([f64; 2], [f64; 2]), tags: &[&str]) {
    let row = || Region {
        name: text(name),
        area: SpatialBox::new(min, max).unwrap(),
        tags: tags.iter().map(|tag| text(tag)).collect::<BTreeSet<_>>(),
    };
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| w.insert(row()))
        .and_then(Acted::executed)
        .unwrap();
}

fn names(rows: Vec<worth_query_host::DisclosedEntity<Region>>) -> Vec<String> {
    let mut names: Vec<String> = (rows.iter())
        .map(|row| {
            row.value(Region::NAME)
                .unwrap()
                .present()
                .unwrap()
                .into_string()
        })
        .collect();
    names.sort();
    names
}

fn placed() -> (worth_query_host::Home<Cad>, Session<Cad>) {
    let (home, editor) = editor_home();
    region(
        &editor,
        "plate",
        ([0.0, 0.0], [10.0, 10.0]),
        &["steel", "bolt"],
    );
    region(&editor, "far", ([20.0, 20.0], [30.0, 30.0]), &["steel"]);
    region(&editor, "pin", ([5.0, 5.0], [6.0, 6.0]), &["brass"]);
    region(&editor, "edge", ([10.5, 10.5], [11.0, 11.0]), &["brass"]);
    (home, editor)
}

#[test]
fn a_spatial_probe_answers_exactly_the_boxes_that_meet_the_area() {
    let (_home, editor) = placed();
    let area = SpatialBox::new([0.0, 0.0], [10.2, 10.2]).unwrap();
    let probe = Probe::overlapping(area).unwrap();
    let found = editor
        .pin()
        .unwrap()
        .probe::<RegionsByArea>(&probe)
        .unwrap();
    assert_eq!(
        names(found),
        ["pin", "plate"],
        "edge shares a grid cell only"
    );
}

#[test]
fn an_each_probe_answers_the_rows_holding_an_element() {
    let (_home, editor) = placed();
    let steel = Probe::Exact(Value::Text("steel".into()));
    assert_eq!(
        names(editor.pin().unwrap().probe::<RegionsByTag>(&steel).unwrap()),
        ["far", "plate"]
    );
    let either = Probe::Any(vec![
        Value::Text("bolt".into()),
        Value::Text("brass".into()),
    ]);
    assert_eq!(
        names(
            editor
                .pin()
                .unwrap()
                .probe::<RegionsByTag>(&either)
                .unwrap()
        ),
        ["edge", "pin", "plate"]
    );
}

#[test]
fn a_spatial_probe_never_matches_a_box_its_reader_may_not_see() {
    let (home, _editor) = placed();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let area = SpatialBox::new([0.0, 0.0], [100.0, 100.0]).unwrap();
    let probe = Probe::overlapping(area).unwrap();
    assert!(viewer
        .pin()
        .unwrap()
        .probe::<RegionsByArea>(&probe)
        .unwrap()
        .is_empty());
    let steel = Probe::Exact(Value::Text("steel".into()));
    assert_eq!(
        names(viewer.pin().unwrap().probe::<RegionsByTag>(&steel).unwrap()),
        ["far", "plate"]
    );
}
