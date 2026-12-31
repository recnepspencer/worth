//! Spatial and `each` indexes answer on their own maintained keys: a
//! spatial probe returns exactly the boxes that meet the area (the grid's
//! wider candidates are narrowed by the exact test), an `each` probe the
//! rows holding an element, and neither discloses a box its reader may
//! not see.

use std::collections::BTreeSet;
use worth_query_ops::PinnedSnapshotOpsExt;

use worth_query_decl::{BoundedString, SpatialBox};
use worth_query_host::SetProbe;
use worth_query_host::{Acted, Run, Session};

use super::fixture::{
    editor_home, principal, text, Cad, CadOp, CadOps, EditCad, Region, RegionsByArea, RegionsByTag,
    VIEWER,
};

fn region(session: &Session<Cad>, name: &str, (min, max): ([f64; 2], [f64; 2]), tags: &[&str]) {
    session
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::InsertRegion {
                    scope: None,
                    name: text(name),
                    area: SpatialBox::new(min, max).unwrap(),
                    tags: tags.iter().map(|tag| text(tag)).collect::<BTreeSet<_>>(),
                }],
            },
        }))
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
    region(
        &editor,
        "edge",
        ([10.2_f64.next_up(); 2], [11.0, 11.0]),
        &["brass"],
    );
    (home, editor)
}

#[test]
fn a_spatial_probe_answers_exactly_the_boxes_that_meet_the_area() {
    let (_home, editor) = placed();
    let area = SpatialBox::new([0.0, 0.0], [10.2, 10.2]).unwrap();
    let found = editor.pin().unwrap().probe::<RegionsByArea>(area).unwrap();
    assert_eq!(
        names(found),
        ["pin", "plate"],
        "edge shares a grid cell only"
    );
}

#[test]
fn an_each_probe_answers_the_rows_holding_an_element() {
    let (_home, editor) = placed();
    let tag = |s| BoundedString::new(s).unwrap();
    let steel = SetProbe::Exact(tag("steel"));
    assert_eq!(
        names(editor.pin().unwrap().probe::<RegionsByTag>(steel).unwrap()),
        ["far", "plate"]
    );
    let either = SetProbe::Any(vec![tag("bolt"), tag("brass")]);
    assert_eq!(
        names(editor.pin().unwrap().probe::<RegionsByTag>(either).unwrap()),
        ["edge", "pin", "plate"]
    );
}

#[test]
fn a_spatial_probe_never_matches_a_box_its_reader_may_not_see() {
    let (home, _editor) = placed();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let area = SpatialBox::new([0.0, 0.0], [100.0, 100.0]).unwrap();
    assert!(viewer
        .pin()
        .unwrap()
        .probe::<RegionsByArea>(area)
        .unwrap()
        .is_empty());
    let steel = SetProbe::Exact(BoundedString::new("steel").unwrap());
    assert_eq!(
        names(viewer.pin().unwrap().probe::<RegionsByTag>(steel).unwrap()),
        ["far", "plate"]
    );
}

#[test]
fn a_probe_checks_posture_on_entry_and_release_for_the_entire_page() {
    use super::fixture::{clock, config_at, open_on, EDITOR};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use worth_query_decl::Timestamp;
    use worth_query_open::{Clock, ManualClock, RamDisk, RamMedia};

    struct Count(Arc<ManualClock>, AtomicUsize);
    impl Clock for Count {
        fn monotonic(&self) -> worth_value::MonotonicInstant {
            self.0.monotonic()
        }

        fn wall(&self) -> Result<Timestamp, worth_value::Error> {
            self.1.fetch_add(1, Ordering::Relaxed);
            self.0.wall()
        }
    }
    let clock = Arc::new(Count(clock(), AtomicUsize::new(0)));
    let home = open_on(RamMedia::new(&RamDisk::new()), config_at(clock.clone()));
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    for name in ["one", "two", "three"] {
        region(&editor, name, ([0.0, 0.0], [1.0, 1.0]), &["steel"]);
    }
    let pin = editor.pin().unwrap();
    clock.1.store(0, Ordering::Relaxed);
    let rows = pin
        .probe::<RegionsByTag>(SetProbe::Exact(BoundedString::new("steel").unwrap()))
        .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(clock.1.load(Ordering::Relaxed), 2);
    assert_eq!(pin.rows_projected(), 3);
}
